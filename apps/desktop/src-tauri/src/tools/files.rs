//! The project's files: `list_files`, `search_files` and `read_file` read them;
//! `edit_file` and `write_file` change them, once the user has accepted the change
//! ([`propose`] shows it, [`apply`] makes it) or if the mode they chose needs no asking.
//! [`Risk`] tells the changes that Auto mode still asks about.
//!
//! Every path goes through [`Root::resolve`]: it must stay inside the project folder
//! once symlinks and junctions are resolved, `.git` is off-limits, and secret files
//! (`.env`, keys, credentials…) are refused, unless the user gave Full access. The model also
//! has the web: a page could ask it to read `.env` and send the values to an address of its
//! choosing.

use std::{
    fmt::Write as _,
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    io::{self, Write as _},
    path::{Component, Path, PathBuf},
    time::Duration,
};

use globset::{GlobBuilder, GlobMatcher};
use ignore::WalkBuilder;
use djinio_core::{FileFacts, ToolStep};
use djinio_i18n::tr;
use djinio_inference::{ToolCall, ToolSpec};
use regex::RegexBuilder;
use serde::{Deserialize, Deserializer};
use serde_json::Value;
use similar::TextDiff;

use super::{Toolbox, documents, invalid_arguments, parse};

pub const LIST_FILES: &str = "list_files";
pub const SEARCH_FILES: &str = "search_files";
pub const READ_FILE: &str = "read_file";
pub const EDIT_FILE: &str = "edit_file";
pub const WRITE_FILE: &str = "write_file";

/// Entries one listing shows.
const MAX_ENTRIES: usize = 300;
/// Matching lines one search shows.
const MAX_MATCHES: usize = 100;
/// Files and folders a listing or a search looks at, so that a huge folder can't stall the answer.
const MAX_WALKED: usize = 20_000;
/// Larger files are neither read nor searched.
const MAX_READ_BYTES: u64 = 4 * 1024 * 1024;
/// Larger files are not changed, and no change may write more.
const MAX_WRITE_BYTES: usize = 1024 * 1024;
/// Names given to a model that lost its way.
const MAX_WAY_BACK: usize = 30;
/// Largest PDF read: most of it is pictures and fonts.
const MAX_PDF_BYTES: u64 = 50 * 1024 * 1024;
/// A longer line is cut when read: one line of minified code would take the whole budget.
const MAX_LINE_CHARS: usize = 2_000;
/// A longer matching line is cut in search results.
const MAX_MATCH_CHARS: usize = 300;
/// Files with matches the step keeps, for the UI.
const MAX_STEP_PATHS: usize = 50;
/// The step keeps at most this much of a diff: steps go to the UI with every progress
/// event, and a diff this long is read in the editor anyway.
const MAX_DIFF_CHARS: usize = 64 * 1024;

/// The tools offered to the model when the files are on.
pub fn specs() -> Vec<ToolSpec> {
    vec![
        ToolSpec {
            name: LIST_FILES.into(),
            description: "List the files and folders of the project (folders end with /, files show \
                          their size), skipping what .gitignore ignores. Without a pattern, lists a \
                          folder's content, top levels first; with a glob pattern such as \"*.rs\" or \
                          \"src/**/*.ts\", lists the matching files."
                .into(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "The folder to list, relative to the project root. Default: the root." },
                    "pattern": { "type": "string", "description": "A glob pattern, relative to that folder. Without a /, it matches file names at any depth." }
                }
            }),
        },
        ToolSpec {
            name: SEARCH_FILES.into(),
            description: "Search the project's text files for a regular expression (Rust regex \
                          syntax; start with (?i) to ignore case), skipping what .gitignore ignores. \
                          Returns the matching lines as path:line: text."
                .into(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "pattern": { "type": "string", "description": "The regular expression to look for." },
                    "path": { "type": "string", "description": "The folder (or file) to search, relative to the project root. Default: the root." },
                    "glob": { "type": "string", "description": "Only search the files matching this glob, e.g. \"*.rs\" or \"src/**/*.ts\"." }
                },
                "required": ["pattern"]
            }),
        },
        ToolSpec {
            name: READ_FILE.into(),
            description: "Read a text file of the project. Lines come numbered (\"   12→text\"); the \
                          numbers are not part of the file. A long file comes in parts: use offset and \
                          limit to read on. PDF documents are read too: their text comes page by page, and offset \
                          and limit then count pages."
                .into(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "The file, relative to the project root, e.g. src/main.rs." },
                    "offset": { "type": "integer", "description": "The first line to read, from 1. Default: 1." },
                    "limit": { "type": "integer", "description": "How many lines to read. Default: as many as fit." }
                },
                "required": ["path"]
            }),
        },
        ToolSpec {
            name: EDIT_FILE.into(),
            description: "Change a file by replacing a piece of its text. old_text must appear exactly \
                          once in the file: copy it from read_file, without the line numbers, with \
                          enough surrounding lines to be unique. The user sees each change."
                .into(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "The file, relative to the project root." },
                    "old_text": { "type": "string", "description": "The exact text to replace, as it is in the file." },
                    "new_text": { "type": "string", "description": "The text to put in its place." }
                },
                "required": ["path", "old_text", "new_text"]
            }),
        },
        ToolSpec {
            name: WRITE_FILE.into(),
            description: "Create a file, or replace all the content of an existing one (prefer edit_file \
                          to change part of a file). Missing folders are created. The user sees each \
                          change. To make a PDF document, give a path that ends in .pdf and write its content \
                          in Markdown (titles, lists, tables, bold): it is laid out on pages for you."
                .into(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "The file, relative to the project root." },
                    "content": { "type": "string", "description": "The whole content of the file." }
                },
                "required": ["path", "content"]
            }),
        },
    ]
}

pub fn handles(name: &str) -> bool {
    matches!(name, LIST_FILES | SEARCH_FILES | READ_FILE | EDIT_FILE | WRITE_FILE)
}

/// Whether the tool changes the project.
pub fn is_change(name: &str) -> bool {
    matches!(name, EDIT_FILE | WRITE_FILE)
}

// Models trained on other assistants use their names (`file_path`, `old_string`): both work.

#[derive(Deserialize)]
struct ListArgs {
    #[serde(default, alias = "folder", alias = "dir")]
    path: Option<String>,
    #[serde(default, alias = "glob")]
    pattern: Option<String>,
}

#[derive(Deserialize)]
struct SearchArgs {
    #[serde(alias = "regex", alias = "query")]
    pattern: String,
    #[serde(default)]
    path: Option<String>,
    #[serde(default, alias = "include")]
    glob: Option<String>,
}

#[derive(Deserialize)]
struct ReadArgs {
    #[serde(alias = "file_path")]
    path: String,
    #[serde(default, deserialize_with = "lenient_number")]
    offset: Option<u64>,
    #[serde(default, deserialize_with = "lenient_number")]
    limit: Option<u64>,
}

#[derive(Deserialize)]
struct EditArgs {
    #[serde(alias = "file_path")]
    path: String,
    #[serde(alias = "old_string")]
    old_text: String,
    #[serde(alias = "new_string")]
    new_text: String,
}

#[derive(Deserialize)]
struct WriteArgs {
    #[serde(alias = "file_path")]
    path: String,
    content: String,
}

/// A line number as models send it: `10`, `10.0` or `"10"` (anything else: none).
pub(super) fn lenient_number<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<u64>, D::Error> {
    Ok(match Option::<Value>::deserialize(deserializer)? {
        Some(Value::Number(n)) => n.as_u64().or_else(|| n.as_f64().filter(|f| *f >= 1.0).map(|f| f as u64)),
        Some(Value::String(s)) => s.trim().parse().ok(),
        _ => None,
    })
}

/// What the step shows while the call runs: the path, or the pattern searched.
pub fn input(call: &ToolCall) -> Option<String> {
    let args: Value = serde_json::from_str(&call.arguments).ok()?;
    let field = |names: &[&str]| {
        names
            .iter()
            .find_map(|name| args.get(*name).and_then(Value::as_str))
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_owned)
    };
    match call.name.as_str() {
        LIST_FILES => {
            let path = field(&["path", "folder", "dir"]);
            let pattern = field(&["pattern", "glob"]);
            match (path, pattern) {
                (Some(path), Some(pattern)) => Some(format!("{}/{pattern}", path.trim_end_matches(['/', '\\']))),
                (path, pattern) => Some(pattern.or(path).unwrap_or_default()),
            }
        }
        SEARCH_FILES => field(&["pattern", "regex", "query"]),
        _ => field(&["path", "file_path"]),
    }
}

/// Runs a call that only reads ([`handles`], not [`is_change`]) and notes what it saw in the step.
pub async fn run(toolbox: &Toolbox<'_>, call: &ToolCall, step: &mut ToolStep) -> Result<String, String> {
    let root = toolbox.files_root.clone().ok_or_else(no_project)?;
    let (name, arguments, budget) = (call.name.clone(), call.arguments.clone(), toolbox.page_chars);
    let open_secrets = toolbox.open_secrets;
    let (text, facts) = blocking(move || {
        let root = Root::open(&root, open_secrets)?;
        let result = match name.as_str() {
            LIST_FILES => list(&root, &parse(&arguments)?, budget),
            SEARCH_FILES => search(&root, &parse(&arguments)?, budget),
            READ_FILE => read(&root, &parse(&arguments)?, budget),
            _ => Err(invalid_arguments(&arguments)),
        };
        result.map_err(|error| match root.way_back(&arguments) {
            Some(names) => format!("{error} {names}"),
            None => error,
        })
    })
    .await?;
    step.files = Some(facts);
    Ok(text)
}

/// A change the model asked for, checked and ready to be made once the user accepts it.
#[derive(Debug)]
pub struct Change {
    /// The project folder and the path as asked for: both are checked again before writing.
    root: PathBuf,
    path: String,
    open_secrets: bool,
    full: PathBuf,
    shown: String,
    /// What the file held when the diff was made (`None`: it didn't exist yet).
    before: Option<Fingerprint>,
    after: Vec<u8>,
    /// The text for the model once the change is made.
    done: String,
    /// Why the user should look at it even in Auto mode.
    pub risk: Option<Risk>,
}

/// What makes a change worth a look before it is made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Risk {
    /// It takes away many more lines than it adds.
    Removes(usize),
    /// The file runs by itself (a script, a hook, CI) or holds hidden settings.
    Runs,
    /// It takes the place of a document whose content the diff can't show.
    Replaces,
}

/// Lines a change may take away, in balance, without being worth a look.
const FEW_LINES: usize = 30;

impl Risk {
    fn of(file: &Resolved, removed: usize, added: usize) -> Option<Self> {
        let lost = removed.saturating_sub(added);
        if runs_by_itself(&file.shown) || runs_by_itself(&file.real) {
            Some(Self::Runs)
        } else if lost > FEW_LINES {
            Some(Self::Removes(lost))
        } else {
            None
        }
    }

    /// For the user, under the title of the change.
    pub fn reason(self) -> String {
        match self {
            Self::Removes(lines) => tr!(
                "Auto asks first: this removes {lines} lines.",
                "Auto demande d'abord : {lines} lignes sont supprimées.",
                "Auto pregunta antes: se eliminan {lines} líneas.",
            ),
            Self::Replaces => tr!(
                "Auto asks first: this replaces a PDF that is already there.",
                "Auto demande d'abord : un PDF déjà présent est remplacé.",
                "Auto pregunta antes: se reemplaza un PDF que ya existe.",
            ),
            Self::Runs => tr!(
                "Auto asks first: this file can run commands by itself, or holds hidden settings.",
                "Auto demande d'abord : ce fichier peut lancer des commandes tout seul, ou contient des réglages cachés.",
                "Auto pregunta antes: este archivo puede ejecutar comandos por sí solo o contiene ajustes ocultos.",
            ),
        }
    }
}

/// Whether a file runs without anyone asking (hooks, CI, editor tasks), or holds commands that
/// nobody reads when it is run. By name: a wrong guess only means one more question.
///
/// Not what sets up the project (`package.json`, `vite.config.ts`…): it only counts in the
/// commands that follow, and Auto would ask about every file of a new project.
fn runs_by_itself(shown: &str) -> bool {
    const EXTENSIONS: [&str; 13] =
        ["sh", "bash", "zsh", "fish", "ps1", "psm1", "psd1", "bat", "cmd", "vbs", "wsf", "reg", "service"];
    /// Hidden files that run nothing by themselves.
    const PLAIN: [&str; 13] = [
        ".gitignore", ".gitattributes", ".gitkeep", ".dockerignore", ".editorconfig", ".prettier", ".eslint", ".stylelint",
        ".nvmrc", ".node-version", ".python-version", ".browserslistrc", ".env",
    ];
    let path = shown.to_lowercase();
    let (folders, name) = path.rsplit_once('/').unwrap_or(("", &path));
    // Hidden folders and files hold settings that apply out of sight: .github, .vscode,
    // .husky, .npmrc, .gitlab-ci.yml…
    folders.split('/').any(|folder| folder.starts_with('.'))
        || (name.starts_with('.') && !(name != ".envrc" && PLAIN.iter().any(|start| name.starts_with(start))))
        || name == "jenkinsfile"
        || name.rsplit_once('.').is_some_and(|(_, extension)| EXTENSIONS.contains(&extension))
}

/// For a model about to make a PDF without having read any file: what it could read.
pub fn read_first(toolbox: &Toolbox<'_>) -> String {
    let root = toolbox.files_root.as_deref().and_then(|root| Root::open(root, toolbox.open_secrets).ok());
    let names = root.and_then(|root| root.names()).unwrap_or_else(|| "none".into());
    format!(
        "Not made yet, because you have read no file. Files at the root of the project: {names}. If the document is about \
         some of them, call `read_file` on each of those now, without asking the user, then `write_file` with their real \
         content, never with placeholders. If it needs none of them, call `write_file` again now."
    )
}

/// Whether a call makes a PDF.
pub fn makes_pdf(call: &ToolCall) -> bool {
    call.name == WRITE_FILE && input(call).is_some_and(|path| path.to_lowercase().ends_with(".pdf"))
}

/// For a model that left holes in a PDF, such as `{{content_of_crepes.md}}`: nothing fills them.
pub fn hollow_pdf(call: &ToolCall) -> Option<String> {
    if !makes_pdf(call) {
        return None;
    }
    let args: WriteArgs = parse(&call.arguments).ok()?;
    let hole = placeholder(&args.content)?;
    Some(format!(
        "Not made: `{hole}` would stand as it is in the PDF, nothing replaces it. Call `write_file` again with the \
         whole text written out in its place, from what you have read."
    ))
}

/// The first line that only announces a text: anything between double braces, or a file named
/// between brackets. A block of code may show such lines.
fn placeholder(content: &str) -> Option<&str> {
    let mut code = false;
    content.lines().map(str::trim).find(|line| {
        if line.starts_with("```") || line.starts_with("~~~") {
            code = !code;
        }
        let between = |open: &str, close: &str| line.strip_prefix(open).and_then(|rest| rest.strip_suffix(close));
        let names_a_file = |inner: &str| {
            let inner = inner.to_lowercase();
            [".md", ".txt", ".csv", ".pdf"].iter().any(|extension| inner.contains(extension))
        };
        !code
            && (between("{{", "}}").is_some()
                || [("[", "]"), ("{", "}"), ("<", ">")].iter().any(|(a, b)| between(a, b).is_some_and(names_a_file)))
    })
}

/// Prepares an `edit_file` or `write_file` call without writing anything, and puts the
/// diff in the step for the user to decide on.
pub async fn propose(toolbox: &Toolbox<'_>, call: &ToolCall, step: &mut ToolStep) -> Result<Change, String> {
    let root = toolbox.files_root.clone().ok_or_else(no_project)?;
    let (name, arguments, open_secrets) = (call.name.clone(), call.arguments.clone(), toolbox.open_secrets);
    let (change, diff) = blocking(move || match name.as_str() {
        EDIT_FILE => propose_edit(&root, &parse(&arguments)?, open_secrets),
        WRITE_FILE => propose_write(&root, &parse(&arguments)?, open_secrets),
        _ => Err(invalid_arguments(&arguments)),
    })
    .await?;
    step.diff = Some(diff);
    Ok(change)
}

/// Makes a change the user accepted, unless the file changed since it was shown.
///
/// Not async, although it writes a file (1 MB at most): the user may stop the answer at any
/// await, and the file would then be written while the step says that it was not.
pub fn apply(change: &Change) -> Result<String, String> {
    apply_now(change)
}

/// File work runs off the async threads: a large folder or a slow disk must not hold up
/// the other answers.
pub(super) async fn blocking<T: Send + 'static>(work: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work).await.map_err(|error| error.to_string())?
}

// --- Paths ---------------------------------------------------------------------------

/// The folder a command runs in: where it is, and its path from the project's root (empty:
/// the root itself).
pub async fn folder(toolbox: &Toolbox<'_>, input: &str) -> Result<(PathBuf, String), String> {
    let dir = toolbox.files_root.clone().ok_or_else(no_project)?;
    let input = input.to_owned();
    blocking(move || {
        // A folder is only gone to: what it holds doesn't matter here.
        let folder = Root::open(&dir, false)?.resolve(&input, Access::Folder)?;
        if !folder.exists {
            return Err(not_found(&folder.shown));
        }
        if !folder.full.is_dir() {
            return Err(not_a_folder(&folder.shown));
        }
        let full = simplified(&folder.full);
        // The Windows shell can't work in a network folder: it would run in C:\Windows instead.
        if cfg!(windows) && full.to_string_lossy().starts_with(r"\\") {
            return Err(network_folder());
        }
        Ok((full, folder.real))
    })
    .await
}

/// Whether a word of a command names a file that may hold keys, passwords or tokens.
pub fn names_a_secret(path: &str) -> bool {
    let names: Vec<String> = path.split(['/', '\\']).filter(|name| !name.is_empty()).map(str::to_owned).collect();
    is_secret(&names)
}

/// The project folder, as the tools see it.
struct Root {
    /// Canonical (links resolved; `\\?\…` on Windows), so that prefixes compare reliably.
    dir: PathBuf,
    /// As the app knows it (and as the system prompt shows it): absolute paths the model
    /// copies from there are accepted too.
    given: PathBuf,
    /// Secret files can be read and changed too.
    open_secrets: bool,
}

/// What a path is used for: the rules differ.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Access {
    /// Listed or searched: secret files may show up by name, never their content.
    Folder,
    Read,
    Write,
}

/// A path the rules allow.
#[derive(Debug)]
struct Resolved {
    /// Where to read or write: inside the root, links resolved.
    full: PathBuf,
    /// As the model and the user see it: relative to the root, with `/` (empty for the root).
    shown: String,
    /// The same once links and short names (`PACKAG~1.JSO`) are resolved.
    real: String,
    exists: bool,
}

impl Root {
    fn open(dir: &Path, open_secrets: bool) -> Result<Self, String> {
        match fs::canonicalize(dir) {
            Ok(canonical) if canonical.is_dir() => Ok(Self { dir: canonical, given: dir.to_owned(), open_secrets }),
            _ => Err(no_project()),
        }
    }

    /// Checks a path the model gave and says where it leads.
    fn resolve(&self, input: &str, access: Access) -> Result<Resolved, String> {
        let mut text = input.trim().replace('\\', "/");
        // `\\?\C:\…` is how Windows writes a canonical path: a local disk, as `C:\…` is.
        if let Some(rest) = text.strip_prefix("//?/")
            && rest.as_bytes().get(1) == Some(&b':')
        {
            text = rest.to_owned();
        }
        let relative = if text.starts_with("//") {
            // UNC and device paths (`\\server\share`, `\\?\…`) are refused before touching
            // anything: even looking one up would make Windows contact that server.
            return Err(outside(input));
        } else if looks_absolute(&text) {
            self.relative_of(Path::new(&text)).ok_or_else(|| outside(input))?
        } else {
            PathBuf::from(&text)
        };

        // By the names first: `src/../..` must not climb out, whatever the links say.
        let mut parts: Vec<String> = Vec::new();
        for component in relative.components() {
            match component {
                Component::CurDir => {}
                Component::ParentDir => {
                    if parts.pop().is_none() {
                        return Err(outside(input));
                    }
                }
                Component::Normal(name) => {
                    let name = name.to_str().filter(|name| valid_name(name)).ok_or_else(|| bad_path(input))?;
                    parts.push(name.to_owned());
                }
                Component::RootDir | Component::Prefix(_) => return Err(outside(input)),
            }
        }

        parts.drain(..self.own_names(&parts));

        // Then on disk: the deepest part that exists, links resolved, must still be inside.
        let requested = parts.iter().fold(self.dir.clone(), |path, name| path.join(name));
        let (existing, missing) = existing_part(&requested).map_err(|error| io_error(input, &error))?;
        // A broken link fails here: it leads nowhere we can check.
        let real = fs::canonicalize(&existing).map_err(|_| outside(input))?;
        let Ok(inner) = real.strip_prefix(&self.dir) else {
            return Err(outside(input));
        };
        if !missing.is_empty() && !real.is_dir() {
            return Err(not_a_folder(&inner_shown(inner)));
        }
        // The rules apply to the path asked for and to the one it leads to: a link named
        // `notes.txt` may lead to `.env`, and so may a short name like `ENV~1` on Windows.
        let real_parts: Vec<String> = inner
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .chain(missing.iter().cloned())
            .collect();
        for names in [&parts, &real_parts] {
            self.check_rules(names, access, missing.is_empty(), input)?;
        }
        let full = missing.iter().fold(real, |path, name| path.join(name));
        Ok(Resolved { full, shown: parts.join("/"), real: real_parts.join("/"), exists: missing.is_empty() })
    }

    /// How many names at the start of the path are those of the project folder itself, as small
    /// models often write them (`recipes/omelette.md` from inside `recipes`, or
    /// `cooking/recipes/omelette.md`). Only when nothing in the project bears the first one. A
    /// single name counts only if the rest exists: a new `app/__init__.py` in `app` is a folder to
    /// create, while two names in a row are never a coincidence.
    fn own_names(&self, parts: &[String]) -> usize {
        let Some(first) = parts.first() else { return 0 };
        if fs::symlink_metadata(self.dir.join(first)).is_ok() {
            return 0;
        }
        let same = |a: &str, b: &str| if cfg!(windows) { a.eq_ignore_ascii_case(b) } else { a == b };
        [&self.given, &self.dir]
            .into_iter()
            .filter_map(|dir| {
                let own: Vec<String> = dir
                    .components()
                    .filter_map(|c| if let Component::Normal(name) = c { name.to_str().map(str::to_owned) } else { None })
                    .collect();
                (1..=own.len().min(parts.len())).rev().find(|&count| {
                    own[own.len() - count..].iter().zip(parts).all(|(a, b)| same(a, b))
                        && (count > 1
                            || fs::symlink_metadata(
                                parts[count..].iter().fold(self.dir.clone(), |path, name| path.join(name)),
                            )
                            .is_ok())
                })
            })
            .max()
            .unwrap_or(0)
    }

    /// What stands at the root, for a model that looks for something where there is nothing:
    /// small ones try one wrong folder after another.
    fn way_back(&self, arguments: &str) -> Option<String> {
        let args: Value = serde_json::from_str(arguments).ok()?;
        let path = ["path", "file_path", "folder", "dir"].iter().find_map(|name| args.get(*name)?.as_str())?;
        if self.resolve(path, Access::Folder).is_ok_and(|place| place.exists) {
            return None;
        }
        let names = self.names()?;
        Some(tr!(
            "At the root of the project: {names}",
            "À la racine du projet : {names}",
            "En la raíz del proyecto: {names}",
        ))
    }

    /// The names of the files and folders at the root; `None` when there are none.
    fn names(&self) -> Option<String> {
        let mut names: Vec<String> = walk(&self.dir)
            .flatten()
            .take(MAX_WALKED)
            .filter(|entry| entry.depth() == 1)
            .filter_map(|entry| {
                let name = entry.file_name().to_str()?;
                let folder = entry.file_type().is_some_and(|kind| kind.is_dir());
                (!self.protects(name)).then(|| if folder { format!("{name}/") } else { name.to_owned() })
            })
            .collect();
        if names.is_empty() {
            return None;
        }
        names.sort_by(|a, b| path_order(a, b));
        if names.len() > MAX_WAY_BACK {
            names.truncate(MAX_WAY_BACK);
            names.push("…".into());
        }
        Some(names.join(", "))
    }

    fn check_rules(&self, names: &[String], access: Access, exists: bool, input: &str) -> Result<(), String> {
        if names.iter().any(|name| name.eq_ignore_ascii_case(".git")) {
            return Err(git_refused(input));
        }
        let refused = match access {
            Access::Folder => false,
            _ if self.open_secrets => false,
            // A new `.env` holds what the model writes there, and nothing it could learn. The
            // folders that keep keys stay shut.
            Access::Write if !exists => in_secret_place(names),
            Access::Read | Access::Write => is_secret(names),
        };
        if refused { Err(secret_refused(input)) } else { Ok(()) }
    }

    /// Whether the content of a listed or searched file must not reach the model.
    fn protects(&self, shown: &str) -> bool {
        !self.open_secrets && is_secret(&shown.split('/').map(str::to_owned).collect::<Vec<_>>())
    }

    /// An absolute path, relative to the root when it is inside (compared by names, so that a
    /// path elsewhere is refused without being looked up).
    fn relative_of(&self, path: &Path) -> Option<PathBuf> {
        [&self.given, &self.dir, &simplified(&self.dir)].into_iter().find_map(|base| strip_base(path, base))
    }
}

/// `C:/…`, `/…` or a drive-relative `C:…`: anything that doesn't start from the root.
fn looks_absolute(text: &str) -> bool {
    let bytes = text.as_bytes();
    text.starts_with('/') || (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
        || Path::new(text).is_absolute()
}

/// `path` without the leading `base`, compared name by name (ignoring case on Windows).
pub(super) fn strip_base(path: &Path, base: &Path) -> Option<PathBuf> {
    let same = |a: Component<'_>, b: Component<'_>| {
        let (a, b) = (a.as_os_str().to_string_lossy(), b.as_os_str().to_string_lossy());
        if cfg!(windows) { a.eq_ignore_ascii_case(&b) } else { a == b }
    };
    let mut rest = path.components();
    for expected in base.components() {
        if !same(rest.next()?, expected) {
            return None;
        }
    }
    Some(rest.as_path().to_owned())
}

/// `C:\…` for a canonical `\\?\C:\…`, as people and models write it.
pub(super) fn simplified(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => PathBuf::from(rest),
        _ => path.to_owned(),
    }
}

/// Names Windows would open differently from how they are written (`.env.` and `.env ` open
/// `.env`, `a.txt:x` a hidden stream, `CON` or `nul.txt` a device) are refused everywhere,
/// so that the rules can't be dodged.
fn valid_name(name: &str) -> bool {
    if name.is_empty() || name.contains(':') || name.ends_with(['.', ' ']) || name.chars().any(char::is_control) {
        return false;
    }
    let stem = name.split('.').next().unwrap_or(name).trim_end().to_ascii_uppercase();
    let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit());
    !device
}

/// The deepest part of `path` that exists (a link counts, even a broken one), and the names
/// below it that don't.
fn existing_part(path: &Path) -> io::Result<(PathBuf, Vec<String>)> {
    let mut existing = path.to_owned();
    let mut missing = Vec::new();
    loop {
        match fs::symlink_metadata(&existing) {
            Ok(_) => break,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let Some(name) = existing.file_name() else { return Err(error) };
                missing.push(name.to_string_lossy().into_owned());
                existing.pop();
            }
            Err(error) => return Err(error),
        }
    }
    missing.reverse();
    Ok((existing, missing))
}

/// Files that may hold keys, passwords or tokens: their content reaches the model with Full
/// access only.
fn is_secret(names: &[String]) -> bool {
    in_secret_place(names) || names.last().is_some_and(|file| is_secret_name(file))
}

/// Where secrets are kept, whatever the name of the file.
fn in_secret_place(names: &[String]) -> bool {
    let Some((file, folders)) = names.split_last() else { return false };
    let is = |name: &str, other: &str| name.eq_ignore_ascii_case(other);
    // These folders hold little else. `.envs` is where Django templates keep them.
    if folders.iter().any(|folder| [".ssh", ".aws", ".gnupg", ".envs"].iter().any(|secret| is(folder, secret))) {
        return true;
    }
    // In these, only one file does: a project may keep manifests or Dockerfiles there.
    let in_folder = |name: &str| folders.last().is_some_and(|folder| is(folder, name));
    (in_folder(".kube") && is(file, "config")) || (in_folder(".docker") && is(file, "config.json"))
}

fn is_secret_name(name: &str) -> bool {
    /// What templates are called: made to be shared, they hold names, not values.
    const TEMPLATES: [&str; 4] = ["example", "sample", "template", "dist"];
    const NAMES: [&str; 10] = [
        ".npmrc", ".pypirc", ".netrc", "_netrc", ".git-credentials", ".htpasswd", ".pgpass", "pgpass.conf", ".dockercfg",
        ".vault-token",
    ];
    const KEYS: [&str; 4] = ["id_rsa", "id_dsa", "id_ecdsa", "id_ed25519"];
    const ENDINGS: [&str; 13] = [
        ".pem", ".key", ".p12", ".pfx", ".jks", ".keystore", ".ppk", ".kdbx", ".tfstate", ".tfstate.backup", ".tfvars",
        ".tfvars.json", "credentials.json",
    ];
    /// Where values are kept, unlike in `secrets.rs` or `secrets.md`.
    const DATA: [&str; 8] = ["yml", "yaml", "json", "toml", "ini", "conf", "properties", "txt"];

    let name = name.to_ascii_lowercase();
    // By the last word: `.env.example`, `.env-example`; not `.env.example.local`.
    let is_template = |stem: &str| stem.rsplit(['.', '-', '_']).next().is_some_and(|word| TEMPLATES.contains(&word));
    // `.env`, `.env.local`, `.env-prod`, `.env~`, `.envrc`; not `.environment` or `.envoy.yaml`.
    if let Some(rest) = name.strip_prefix(".env")
        && (rest.starts_with("rc") || !rest.starts_with(|c: char| c.is_ascii_alphabetic()))
    {
        return !is_template(rest);
    }
    // `prod.env`, as docker-compose's `env_file` takes them.
    if let Some(stem) = name.strip_suffix(".env") {
        return !is_template(stem);
    }
    let stem = name.split('.').next().unwrap_or_default();
    if NAMES.contains(&name.as_str()) || KEYS.contains(&stem) || ENDINGS.iter().any(|ending| name.ends_with(ending)) {
        return true;
    }
    // `secrets.yml`, `secret.prod.yaml`, `credentials.toml`; not `secrets.example.yml`.
    let Some((before, extension)) = name.rsplit_once('.') else { return false };
    let account = ["service-account", "service_account", "serviceaccount", "client_secret", "client-secret"]
        .iter()
        .any(|start| name.starts_with(start));
    !is_template(before)
        && ((matches!(stem, "secret" | "secrets" | "credentials") && DATA.contains(&extension))
            || (account && extension == "json"))
}

/// A path below the root as the model and the user see it: `src/main.rs`.
fn inner_shown(inner: &Path) -> String {
    inner.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/")
}

// --- Listing and searching -----------------------------------------------------------

/// A glob as the tools take it: with a `/`, matched against the path below the folder
/// searched; without, against file names at any depth (as in .gitignore). Small models also ask
/// for several at once, `a.md|b.md`, which no glob means.
struct Pattern(Vec<(GlobMatcher, bool)>);

impl Pattern {
    fn new(glob: &str) -> Result<Self, String> {
        let glob = glob.trim().replace('\\', "/");
        let several = !glob.contains(['{', '[']);
        let one = |glob: &str| {
            let glob = glob.trim().trim_start_matches("./").trim_start_matches('/');
            let matcher = GlobBuilder::new(glob)
                .literal_separator(true)
                .case_insensitive(cfg!(windows))
                .build()
                .map_err(|error| invalid_glob(glob, &error))?
                .compile_matcher();
            Ok((matcher, !glob.contains('/')))
        };
        glob.split(|c| several && c == '|').filter(|part| !part.trim().is_empty()).map(one).collect::<Result<_, _>>().map(Self)
    }

    fn matches(&self, below: &Path) -> bool {
        self.0.iter().any(|(matcher, by_name)| {
            if *by_name { below.file_name().is_some_and(|name| matcher.is_match(name)) } else { matcher.is_match(below) }
        })
    }
}

/// The folder's content as git sees it: ignored files and `.git` left out. Links are not
/// followed, so a link out of the project leads nowhere.
fn walk(dir: &Path) -> ignore::Walk {
    WalkBuilder::new(dir)
        // `.github/`, `.env.example`… are part of the project.
        .hidden(false)
        // .gitignore counts even in a folder that is not a repository (yet).
        .require_git(false)
        .follow_links(false)
        .filter_entry(|entry| !entry.file_name().eq_ignore_ascii_case(".git"))
        // The same order every time: results don't move between two identical calls.
        .sort_by_file_name(|a, b| a.cmp(b))
        .build()
}

struct Entry {
    depth: usize,
    shown: String,
    folder: bool,
    link: bool,
    protected: bool,
    size: u64,
}

impl Entry {
    /// The entry as the model reads it: `src/`, `src/main.rs  (1.2 KB)`.
    fn line(&self) -> String {
        if self.folder {
            return format!("{}/\n", self.shown);
        }
        if self.link {
            return format!("{}  (link)\n", self.shown);
        }
        let note = if self.protected { "  (protected: may hold secrets, can't be read)" } else { "" };
        format!("{}  ({}){note}\n", self.shown, size(self.size))
    }
}

fn list(root: &Root, args: &ListArgs, budget: usize) -> Result<(String, FileFacts), String> {
    let folder = root.resolve(args.path.as_deref().unwrap_or_default(), Access::Folder)?;
    if !folder.exists {
        return Err(not_found(&folder.shown));
    }
    if !folder.full.is_dir() {
        return Err(not_a_folder(&folder.shown));
    }
    let pattern = args.pattern.as_deref().map(str::trim).filter(|p| !p.is_empty()).map(Pattern::new).transpose()?;

    let mut entries = Vec::new();
    let mut cut = false;
    for (walked, entry) in walk(&folder.full).flatten().filter(|entry| entry.depth() > 0).enumerate() {
        if walked == MAX_WALKED {
            cut = true;
            break;
        }
        let (Ok(below), Ok(inner)) = (entry.path().strip_prefix(&folder.full), entry.path().strip_prefix(&root.dir))
        else {
            continue;
        };
        if pattern.as_ref().is_some_and(|pattern| !pattern.matches(below)) {
            continue;
        }
        let kind = entry.file_type();
        let folder = kind.is_some_and(|kind| kind.is_dir());
        let shown = inner_shown(inner);
        entries.push(Entry {
            depth: entry.depth(),
            protected: root.protects(&shown),
            shown,
            folder,
            link: kind.is_some_and(|kind| kind.is_symlink()),
            size: if folder { 0 } else { entry.metadata().map_or(0, |meta| meta.len()) },
        });
    }

    let total = entries.len();
    if pattern.is_none() {
        // The top levels first: the model sees the shape of the project, then asks for more.
        entries.sort_by(|a, b| a.depth.cmp(&b.depth).then_with(|| path_order(&a.shown, &b.shown)));
    } else {
        entries.sort_by(|a, b| path_order(&a.shown, &b.shown));
    }
    entries.truncate(MAX_ENTRIES);
    // What fits in the model's context, and one entry at least.
    let mut used = 0;
    let fitting = entries
        .iter()
        .take_while(|entry| {
            used += entry.line().len();
            used <= budget
        })
        .count();
    entries.truncate(fitting.max(1));
    entries.sort_by(|a, b| path_order(&a.shown, &b.shown));

    let place = if folder.shown.is_empty() { "the project root".to_owned() } else { format!("{}/", folder.shown) };
    let mut text = String::new();
    if entries.is_empty() {
        match &args.pattern {
            Some(pattern) if !pattern.trim().is_empty() => {
                let _ = write!(text, "No file matches \"{}\" in {place}.", pattern.trim());
                if let Some(names) = root.names() {
                    let _ = write!(text, " At the root of the project: {names}.");
                }
            }
            _ => {
                let _ = write!(text, "{place} is empty (or everything in it is ignored by .gitignore).");
            }
        }
    }
    for entry in &entries {
        text.push_str(&entry.line());
    }
    if total > entries.len() || cut {
        let more = total - entries.len();
        let _ = write!(
            text,
            "…and {}{more} more. List a subfolder, or give a pattern, to see them.",
            if cut { "at least " } else { "" }
        );
    }
    let facts = FileFacts { count: total as u64, more: cut || total > entries.len(), ..FileFacts::default() };
    Ok((text.trim_end().to_owned(), facts))
}

/// Paths in the order of a file tree: by folder, then by name, ignoring case.
fn path_order(a: &str, b: &str) -> std::cmp::Ordering {
    let key = |path: &str| path.to_lowercase();
    key(a).split('/').cmp(key(b).split('/')).then_with(|| a.cmp(b))
}

fn size(bytes: u64) -> String {
    match bytes {
        0..1_024 => format!("{bytes} B"),
        1_024..1_048_576 => format!("{:.1} KB", bytes as f64 / 1_024.0),
        _ => format!("{:.1} MB", bytes as f64 / 1_048_576.0),
    }
}

fn search(root: &Root, args: &SearchArgs, budget: usize) -> Result<(String, FileFacts), String> {
    if args.pattern.is_empty() {
        return Err(invalid_arguments(&serde_json::json!({ "pattern": "" }).to_string()));
    }
    let regex = RegexBuilder::new(&args.pattern)
        .size_limit(1 << 20)
        .build()
        .map_err(|error| invalid_regex(&error))?;
    let place = root.resolve(args.path.as_deref().unwrap_or_default(), Access::Folder)?;
    if !place.exists {
        return Err(not_found(&place.shown));
    }
    if place.full.is_file() {
        // One file: the same rules as for reading it.
        root.resolve(args.path.as_deref().unwrap_or_default(), Access::Read)?;
    }
    let glob = args.glob.as_deref().map(str::trim).filter(|g| !g.is_empty()).map(Pattern::new).transpose()?;

    let mut lines = Vec::new();
    let mut paths = Vec::new();
    let mut used = 0;
    let mut walked = 0;
    let mut more = false;
    'files: for entry in walk(&place.full).flatten() {
        if !entry.file_type().is_some_and(|kind| kind.is_file()) {
            continue;
        }
        walked += 1;
        if walked > MAX_WALKED {
            more = true;
            break;
        }
        let Ok(inner) = entry.path().strip_prefix(&root.dir) else { continue };
        let shown = inner_shown(inner);
        let below = entry.path().strip_prefix(&place.full).unwrap_or(inner);
        if root.protects(&shown)
            || glob.as_ref().is_some_and(|glob| !below.as_os_str().is_empty() && !glob.matches(below))
            || entry.metadata().is_ok_and(|meta| meta.len() > MAX_READ_BYTES)
        {
            continue;
        }
        let Ok(bytes) = fs::read(entry.path()) else { continue };
        if is_binary(&bytes) {
            continue;
        }
        for (index, line) in String::from_utf8_lossy(&bytes).lines().enumerate() {
            if !regex.is_match(line) {
                continue;
            }
            let found = format!("{shown}:{}: {}", index + 1, cut_line(line.trim_end(), MAX_MATCH_CHARS));
            if lines.len() == MAX_MATCHES || (!lines.is_empty() && used + found.len() > budget) {
                more = true;
                break 'files;
            }
            used += found.len() + 1;
            lines.push(found);
            if paths.last() != Some(&shown) && paths.len() < MAX_STEP_PATHS {
                paths.push(shown.clone());
            }
        }
    }

    let place = if place.shown.is_empty() { "the project".to_owned() } else { place.shown };
    let text = if lines.is_empty() {
        format!("No matches for /{}/ in {place}.", args.pattern)
    } else {
        let mut text = format!("Matches for /{}/ in {place}:\n\n{}", args.pattern, lines.join("\n"));
        if more {
            text.push_str("\n\n[Only these matches are shown: narrow the search with path or glob.]");
        }
        text
    };
    Ok((text, FileFacts { count: lines.len() as u64, paths, more, ..FileFacts::default() }))
}

// --- Reading -------------------------------------------------------------------------

fn read(root: &Root, args: &ReadArgs, budget: usize) -> Result<(String, FileFacts), String> {
    let file = root.resolve(&args.path, Access::Read)?;
    if is_pdf(&file) {
        return read_pdf(&file, args, budget);
    }
    let bytes = read_text_file(&file, MAX_READ_BYTES)?;
    let text = text_of(&bytes).ok_or_else(|| not_text(&file.shown))?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let lines: Vec<&str> = text.lines().collect();
    let total = lines.len();
    if total == 0 {
        return Ok(("(The file is empty.)".into(), FileFacts::default()));
    }
    let first = args.offset.unwrap_or(1).max(1) as usize;
    if first > total {
        return Err(past_end(&file.shown, total));
    }
    let wanted_last = args.limit.map_or(total, |limit| (first - 1).saturating_add(limit.max(1) as usize).min(total));

    let mut out = String::new();
    let mut last = first - 1;
    for (number, line) in (first..).zip(&lines[first - 1..wanted_last]) {
        let numbered = format!("{number:>6}→{}\n", cut_line(line, MAX_LINE_CHARS));
        // At least one line, however long: otherwise the model could never read on.
        if !out.is_empty() && out.len() + numbered.len() > budget {
            break;
        }
        out.push_str(&numbered);
        last = number;
    }
    if last < total {
        let _ = write!(out, "\n[Lines {first}–{last} of {total}. To read on, call read_file with offset {}.]", last + 1);
    } else if first > 1 {
        let _ = write!(out, "\n[Lines {first}–{last} of {total}: the end of the file.]");
    }
    let facts = FileFacts {
        count: total as u64,
        lines: Some([first as u64, last as u64]),
        more: first > 1 || last < total,
        ..FileFacts::default()
    };
    Ok((out.trim_end().to_owned(), facts))
}

/// Where a PDF of the project is, to open it for the user.
pub fn pdf_at(root: &Path, path: &str) -> Result<PathBuf, String> {
    let file = Root::open(root, false)?.resolve(path, Access::Read)?;
    if !is_pdf(&file) || !file.full.is_file() {
        return Err(not_found(&file.shown));
    }
    Ok(file.full)
}

/// By its name: what `write_file` makes there too.
fn is_pdf(file: &Resolved) -> bool {
    file.shown.to_lowercase().ends_with(".pdf")
}

fn read_pdf(file: &Resolved, args: &ReadArgs, budget: usize) -> Result<(String, FileFacts), String> {
    let bytes = read_text_file(file, MAX_PDF_BYTES)?;
    let pages = djinio_pdf::read(bytes).map_err(|error| crate::documents::unreadable(error).to_string())?;
    if pages.iter().all(|page| page.scanned) {
        return Err(no_text(&file.shown));
    }
    let pages: Vec<String> = pages.into_iter().map(|page| page.text).collect();
    let first = args.offset.unwrap_or(1).max(1) as usize;
    let count = args.limit.map_or(usize::MAX, |limit| limit.max(1) as usize);
    documents::read(&file.shown, &pages, first, count, budget, "read_file with offset")
}

/// The bytes of a file that exists and is not too large to read or change.
fn read_text_file(file: &Resolved, limit: u64) -> Result<Vec<u8>, String> {
    if file.shown.is_empty() {
        return Err(is_a_folder(""));
    }
    if !file.exists {
        return Err(not_found(&file.shown));
    }
    let meta = fs::metadata(&file.full).map_err(|error| io_error(&file.shown, &error))?;
    if meta.is_dir() {
        return Err(is_a_folder(&file.shown));
    }
    if meta.len() > limit {
        return Err(too_big(&file.shown, meta.len(), limit));
    }
    fs::read(&file.full).map_err(|error| io_error(&file.shown, &error))
}

fn is_binary(bytes: &[u8]) -> bool {
    bytes[..bytes.len().min(8_192)].contains(&0)
}

/// The text of a file; `None` for binaries and encodings other than UTF-8.
fn text_of(bytes: &[u8]) -> Option<&str> {
    if is_binary(bytes) { None } else { std::str::from_utf8(bytes).ok() }
}

fn cut_line(line: &str, max: usize) -> String {
    match line.char_indices().nth(max) {
        Some((end, _)) => format!("{}… [line cut]", &line[..end]),
        None => line.to_owned(),
    }
}

// --- Changing ------------------------------------------------------------------------

/// What a file held, to notice that it changed while the user was reading the diff.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Fingerprint {
    len: usize,
    hash: u64,
}

impl Fingerprint {
    fn of(bytes: &[u8]) -> Self {
        let mut hasher = DefaultHasher::new();
        bytes.hash(&mut hasher);
        Self { len: bytes.len(), hash: hasher.finish() }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LineEnding {
    Lf,
    Crlf,
}

/// Whether the text uses both line endings.
fn mixed_line_endings(text: &str) -> bool {
    let crlf = text.matches("\r\n").count();
    crlf > 0 && crlf < text.matches('\n').count()
}

/// The line ending most lines of the text use.
fn line_ending(text: &str) -> LineEnding {
    let crlf = text.matches("\r\n").count();
    if crlf > 0 && crlf >= text.matches('\n').count() - crlf { LineEnding::Crlf } else { LineEnding::Lf }
}

/// The text with the file's line endings: models write `\n`, and a CRLF file must stay CRLF.
fn with_line_ending(text: &str, ending: LineEnding) -> String {
    let lf = text.replace("\r\n", "\n");
    match ending {
        LineEnding::Lf => lf,
        LineEnding::Crlf => lf.replace('\n', "\r\n"),
    }
}

/// How many times `needle` appears in `text` (counting overlaps, stopping at 2), and where first.
fn occurrences(text: &str, needle: &str) -> (usize, Option<usize>) {
    let (mut count, mut first, mut from) = (0, None, 0);
    while let Some(index) = text[from..].find(needle) {
        let at = from + index;
        first.get_or_insert(at);
        count += 1;
        if count > 1 {
            break;
        }
        // "aa" appears twice in "aaa": replacing "the" one would be a guess.
        from = at + needle.chars().next().map_or(1, char::len_utf8);
    }
    (count, first)
}

fn propose_edit(root: &Path, args: &EditArgs, open_secrets: bool) -> Result<(Change, String), String> {
    let dir = Root::open(root, open_secrets)?;
    let file = dir.resolve(&args.path, Access::Write)?;
    if is_pdf(&file) && file.exists {
        return Err(whole_pdf(&file.shown));
    }
    let bytes = read_text_file(&file, MAX_WRITE_BYTES as u64).map_err(|error| {
        if file.exists { error } else { format!("{error} {}", use_write_file()) }
    })?;
    let text = text_of(&bytes).ok_or_else(|| not_text(&file.shown))?;
    if args.old_text.is_empty() {
        return Err(empty_old_text());
    }
    let ending = line_ending(text);
    let (mut old, mut new) = (with_line_ending(&args.old_text, ending), with_line_ending(&args.new_text, ending));
    let (mut count, mut at) = occurrences(text, &old);
    if count == 0 && old != args.old_text {
        // A file with mixed line endings: the text as the model wrote it may be there.
        (old, new) = (args.old_text.clone(), args.new_text.clone());
        (count, at) = occurrences(text, &old);
    }
    let at = match (count, at) {
        (1, Some(at)) => at,
        (0, _) => return Err(old_text_missing(&file.shown)),
        _ => return Err(old_text_repeated(&file.shown)),
    };
    if old == new {
        return Err(no_change(&file.shown));
    }
    let after = format!("{}{new}{}", &text[..at], &text[at + old.len()..]);
    if after.len() > MAX_WRITE_BYTES {
        return Err(content_too_big());
    }
    let diff = unified(&file.shown, Some(text), &after);
    let (removed, added) = (old.lines().count().max(1), new.lines().count());
    let done = format!("Edited {}: replaced {removed} line(s) with {added}.", file.shown);
    let risk = Risk::of(&file, removed, added);
    Ok((change(&dir, &args.path, file, Some(&bytes), after, done, risk), diff))
}

fn propose_write(root: &Path, args: &WriteArgs, open_secrets: bool) -> Result<(Change, String), String> {
    let dir = Root::open(root, open_secrets)?;
    let file = dir.resolve(&args.path, Access::Write)?;
    if file.shown.is_empty() || file.full.is_dir() {
        return Err(is_a_folder(&file.shown));
    }
    if args.content.len() > MAX_WRITE_BYTES {
        return Err(content_too_big());
    }
    if is_pdf(&file) {
        return propose_pdf(&dir, args, file);
    }
    let before = if file.exists { Some(read_text_file(&file, MAX_WRITE_BYTES as u64)?) } else { None };
    let old = match &before {
        Some(bytes) => Some(text_of(bytes).ok_or_else(|| not_text(&file.shown))?),
        None => None,
    };
    let after = match old {
        Some(old) => {
            // The file keeps its line endings, and its byte order mark if it had one.
            let mut after = with_line_ending(&args.content, line_ending(old));
            if old.starts_with('\u{feff}') && !after.starts_with('\u{feff}') {
                after.insert(0, '\u{feff}');
            }
            if after == old {
                return Err(no_change(&file.shown));
            }
            after
        }
        None => args.content.clone(),
    };
    let mut diff = unified(&file.shown, old, &after);
    // The diff leaves the carriage returns out: lines that only lose or gain one would
    // change without the user knowing.
    if old.is_some_and(mixed_line_endings) && after.contains('\n') {
        diff = with_note(&diff, &endings_unified(line_ending(&after)));
    }
    let lines = after.lines().count();
    let done = if before.is_some() {
        format!("Wrote {} ({lines} lines).", file.shown)
    } else {
        format!("Created {} ({lines} lines).", file.shown)
    };
    let risk = Risk::of(&file, old.map_or(0, |old| old.lines().count()), lines);
    Ok((change(&dir, &args.path, file, before.as_deref(), after, done, risk), diff))
}

/// A PDF laid out from Markdown: the user reads the text it is made from.
fn propose_pdf(dir: &Root, args: &WriteArgs, file: Resolved) -> Result<(Change, String), String> {
    if args.content.trim().is_empty() {
        return Err(empty_pdf());
    }
    let before = if file.exists { Some(read_text_file(&file, MAX_PDF_BYTES)?) } else { None };
    let name = file.shown.rsplit('/').next().unwrap_or(&file.shown);
    let title = name.rsplit_once('.').map_or(name, |(title, _)| title);
    let after = djinio_pdf::write(&args.content, title).map_err(|_| pdf_failed())?;
    let mut diff = unified(&file.shown, None, &format!("{}\n", args.content.trim_end()));
    let mut risk = Risk::of(&file, 0, 0);
    if before.is_some() {
        diff = with_note(&diff.replacen("/dev/null", &format!("a/{}", file.shown), 1), &pdf_replaced());
        risk = risk.or(Some(Risk::Replaces));
    }
    let done = format!("Made {}, a PDF laid out from this Markdown.", file.shown);
    Ok((change(dir, &args.path, file, before.as_deref(), after, done, risk), diff))
}

fn change(
    root: &Root,
    path: &str,
    file: Resolved,
    before: Option<&[u8]>,
    after: impl Into<Vec<u8>>,
    done: String,
    risk: Option<Risk>,
) -> Change {
    Change {
        root: root.given.clone(),
        path: path.to_owned(),
        open_secrets: root.open_secrets,
        full: file.full,
        shown: file.shown,
        before: before.map(Fingerprint::of),
        after: after.into(),
        done,
        risk,
    }
}

/// The change as the user reads it: a unified diff, from `/dev/null` for a new file. Lines
/// that start with `\` are notes for the user, which the UI also shows next to the title.
fn unified(shown: &str, before: Option<&str>, after: &str) -> String {
    // Without the carriage returns and the byte order mark: they would show as stray
    // characters, and the file keeps its own anyway.
    let plain = |text: &str| text.strip_prefix('\u{feff}').unwrap_or(text).replace("\r\n", "\n");
    let (old, new) = (before.map(plain).unwrap_or_default(), plain(after));
    let old_name = if before.is_some() { format!("a/{shown}") } else { "/dev/null".to_owned() };
    let new_name = format!("b/{shown}");
    let diff = TextDiff::configure()
        .timeout(Duration::from_secs(2))
        .diff_lines(&old, &new)
        .unified_diff()
        .context_radius(3)
        .header(&old_name, &new_name)
        .to_string();
    if diff.is_empty() {
        // No line changes (a new empty file): the header alone still says what is made.
        return format!("--- {old_name}\n+++ {new_name}\n");
    }
    if diff.len() <= MAX_DIFF_CHARS {
        return diff;
    }
    let mut end = MAX_DIFF_CHARS;
    while !diff.is_char_boundary(end) {
        end -= 1;
    }
    let kept = &diff[..diff[..end].rfind('\n').map_or(end, |newline| newline + 1)];
    let left = &diff[kept.len()..];
    let count = |sign: char| left.lines().filter(|line| line.starts_with(sign)).count();
    format!("{kept}\\ {}\n", diff_cut(left.lines().count(), count('+'), count('-')))
}

/// The diff with a note for the user right below its two header lines.
fn with_note(diff: &str, note: &str) -> String {
    let header = diff.match_indices('\n').nth(1).map_or(diff.len(), |(at, _)| at + 1);
    format!("{}\\ {note}\n{}", &diff[..header], &diff[header..])
}

fn apply_now(change: &Change) -> Result<String, String> {
    let root = Root::open(&change.root, change.open_secrets)?;
    let file = root.resolve(&change.path, Access::Write)?;
    // The file changed (or a link appeared) while the user was reading the diff: the diff
    // no longer says what writing would do.
    let now = if file.exists {
        Some(Fingerprint::of(&fs::read(&file.full).map_err(|error| io_error(&change.shown, &error))?))
    } else {
        None
    };
    if file.full != change.full || now != change.before {
        return Err(stale(&change.shown));
    }
    if let Some(parent) = file.full.parent() {
        fs::create_dir_all(parent).map_err(|error| write_failed(&change.shown, &error))?;
    }
    write_atomically(&file.full, &change.after).map_err(|error| write_failed(&change.shown, &error))?;
    Ok(change.done.clone())
}

/// Writes a temporary file next to the target, then renames it over: an editor, a build or
/// a crash never sees half a file.
fn write_atomically(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let dir = path.parent().ok_or_else(|| io::Error::other("no folder"))?;
    let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let temp = dir.join(format!(".{name}.{}.djinio-tmp", djinio_core::new_id()));
    let result = (|| {
        let mut file = fs::OpenOptions::new().write(true).create_new(true).open(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        // An executable script stays executable.
        #[cfg(unix)]
        if let Ok(meta) = fs::metadata(path) {
            fs::set_permissions(&temp, meta.permissions())?;
        }
        fs::rename(&temp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

// --- Messages (the user sees them, and the model reads them) ------------------------

fn no_project() -> String {
    tr!(
        "This conversation's project folder can't be found.",
        "Le dossier du projet de cette conversation est introuvable.",
        "No se encuentra la carpeta del proyecto de esta conversación.",
    )
}

fn network_folder() -> String {
    tr!(
        "Commands can't run in a network folder on Windows.",
        "Sous Windows, les commandes ne peuvent pas s'exécuter dans un dossier réseau.",
        "En Windows, los comandos no se pueden ejecutar en una carpeta de red.",
    )
}

fn outside(path: &str) -> String {
    tr!(
        "{path} is outside the project: paths are relative to the project root, e.g. src/main.rs.",
        "{path} est hors du projet : les chemins partent de la racine du projet, par exemple src/main.rs.",
        "{path} está fuera del proyecto: las rutas son relativas a la raíz del proyecto, p. ej. src/main.rs.",
    )
}

fn bad_path(path: &str) -> String {
    tr!(
        "\"{path}\" is not a valid file path.",
        "« {path} » n'est pas un chemin de fichier valide.",
        "«{path}» no es una ruta de archivo válida.",
    )
}

fn git_refused(path: &str) -> String {
    tr!(
        "{path} is inside .git, which the file tools don't open.",
        "{path} est dans .git, que les outils de fichiers n'ouvrent pas.",
        "{path} está dentro de .git, que las herramientas de archivos no abren.",
    )
}

fn secret_refused(path: &str) -> String {
    tr!(
        "{path} is protected: it may hold secrets (keys, passwords, tokens), so the file tools only open it in the Full access mode, which the user chooses. If a value from it is needed, ask them to paste it.",
        "{path} est protégé : il peut contenir des secrets (clés, mots de passe, jetons), les outils de fichiers ne l'ouvrent donc que dans le mode Accès total, que l'utilisateur choisit. Si une valeur de ce fichier est nécessaire, demandez-lui de la coller.",
        "{path} está protegido: puede contener secretos (claves, contraseñas, tokens), así que las herramientas de archivos solo lo abren en el modo Acceso total, que elige el usuario. Si hace falta un valor de él, pídele que lo pegue.",
    )
}

fn shown_or_root(path: &str) -> String {
    if path.is_empty() { tr!("The project root", "La racine du projet", "La raíz del proyecto") } else { path.to_owned() }
}

fn not_found(path: &str) -> String {
    let path = shown_or_root(path);
    tr!("{path} doesn't exist.", "{path} n'existe pas.", "{path} no existe.")
}

fn use_write_file() -> String {
    tr!("Use write_file to create it.", "Utilisez write_file pour le créer.", "Usa write_file para crearlo.")
}

fn not_a_folder(path: &str) -> String {
    tr!("{path} is a file, not a folder.", "{path} est un fichier, pas un dossier.", "{path} es un archivo, no una carpeta.")
}

fn is_a_folder(path: &str) -> String {
    let path = shown_or_root(path);
    tr!(
        "{path} is a folder: list it with list_files.",
        "{path} est un dossier : listez-le avec list_files.",
        "{path} es una carpeta: lístala con list_files.",
    )
}

fn too_big(path: &str, bytes: u64, limit: u64) -> String {
    let (size, limit) = (size(bytes), size(limit));
    tr!(
        "{path} is too large ({size}): the limit is {limit}. Search it with search_files instead.",
        "{path} est trop gros ({size}) : la limite est de {limit}. Cherchez-y plutôt avec search_files.",
        "{path} es demasiado grande ({size}): el límite es {limit}. Busca en él con search_files.",
    )
}

fn content_too_big() -> String {
    let limit = size(MAX_WRITE_BYTES as u64);
    tr!(
        "The new content is too large: the limit is {limit}.",
        "Le nouveau contenu est trop gros : la limite est de {limit}.",
        "El nuevo contenido es demasiado grande: el límite es {limit}.",
    )
}

fn not_text(path: &str) -> String {
    tr!(
        "{path} is not a UTF-8 text file (binary, or another encoding): the file tools can't open it.",
        "{path} n'est pas un fichier texte UTF-8 (binaire, ou autre encodage) : les outils de fichiers ne peuvent pas l'ouvrir.",
        "{path} no es un archivo de texto UTF-8 (binario, u otra codificación): las herramientas de archivos no pueden abrirlo.",
    )
}

fn past_end(path: &str, total: usize) -> String {
    tr!(
        "{path} has only {total} lines.",
        "{path} n'a que {total} lignes.",
        "{path} solo tiene {total} líneas.",
    )
}

fn io_error(path: &str, error: &io::Error) -> String {
    tr!("Can't access {path}: {error}", "Accès impossible à {path} : {error}", "No se puede acceder a {path}: {error}")
}

fn invalid_regex(error: &regex::Error) -> String {
    tr!(
        "The pattern is not a valid regular expression: {error}",
        "Le motif n'est pas une expression régulière valide : {error}",
        "El patrón no es una expresión regular válida: {error}",
    )
}

fn invalid_glob(glob: &str, error: &globset::Error) -> String {
    tr!(
        "\"{glob}\" is not a valid glob pattern: {error}",
        "« {glob} » n'est pas un motif glob valide : {error}",
        "«{glob}» no es un patrón glob válido: {error}",
    )
}

fn empty_old_text() -> String {
    tr!(
        "old_text is empty: give the exact text to replace, or use write_file to create a file.",
        "old_text est vide : donnez le texte exact à remplacer, ou utilisez write_file pour créer un fichier.",
        "old_text está vacío: da el texto exacto que reemplazar, o usa write_file para crear un archivo.",
    )
}

fn no_text(path: &str) -> String {
    tr!(
        "{path} is a scan: its pages are pictures, without text to read. The user can join it to a message, for a model that sees pictures.",
        "{path} est un document scanné : ses pages sont des images, sans texte à lire. L'utilisateur peut le joindre à un message, pour un modèle qui voit les images.",
        "{path} es un documento escaneado: sus páginas son imágenes, sin texto que leer. El usuario puede adjuntarlo a un mensaje, para un modelo que vea imágenes.",
    )
}

fn whole_pdf(path: &str) -> String {
    tr!(
        "Part of a PDF can't be changed: make {path} again with write_file, with its whole content in Markdown.",
        "On ne peut pas modifier une partie d'un PDF : refaites {path} avec write_file, avec tout son contenu en Markdown.",
        "No se puede cambiar una parte de un PDF: vuelve a crear {path} con write_file, con todo su contenido en Markdown.",
    )
}

fn empty_pdf() -> String {
    tr!(
        "A PDF needs a content: write it in Markdown.",
        "Un PDF a besoin d'un contenu : écrivez-le en Markdown.",
        "Un PDF necesita contenido: escríbelo en Markdown.",
    )
}

fn pdf_failed() -> String {
    tr!(
        "This text could not be laid out as a PDF.",
        "Ce texte n'a pas pu être mis en page en PDF.",
        "Este texto no se pudo maquetar como PDF.",
    )
}

fn pdf_replaced() -> String {
    tr!(
        "The PDF already there is replaced by this text.",
        "Le PDF déjà présent est remplacé par ce texte.",
        "El PDF que ya existe se reemplaza por este texto.",
    )
}

fn no_change(path: &str) -> String {
    tr!(
        "This would not change {path}: it already has this content.",
        "Cela ne changerait rien à {path} : il a déjà ce contenu.",
        "Esto no cambiaría {path}: ya tiene este contenido.",
    )
}

fn old_text_missing(path: &str) -> String {
    tr!(
        "old_text was not found in {path}. Read the file again and copy the exact text, spaces and indentation included, without the line numbers.",
        "old_text est introuvable dans {path}. Relisez le fichier et copiez le texte exact, espaces et indentation compris, sans les numéros de ligne.",
        "old_text no se encuentra en {path}. Vuelve a leer el archivo y copia el texto exacto, con espacios y sangría, sin los números de línea.",
    )
}

fn old_text_repeated(path: &str) -> String {
    tr!(
        "old_text appears several times in {path}: add surrounding lines so that it matches exactly once.",
        "old_text apparaît plusieurs fois dans {path} : ajoutez des lignes autour pour qu'il n'apparaisse qu'une fois.",
        "old_text aparece varias veces en {path}: añade líneas de alrededor para que coincida una sola vez.",
    )
}

fn stale(path: &str) -> String {
    tr!(
        "{path} changed after the change was shown, so it was not made. Read the file again before changing it.",
        "{path} a changé après l'affichage de la modification, qui n'a donc pas été faite. Relisez le fichier avant de le modifier.",
        "{path} cambió después de mostrarse el cambio, así que no se aplicó. Vuelve a leer el archivo antes de cambiarlo.",
    )
}

fn write_failed(path: &str, error: &io::Error) -> String {
    tr!("Couldn't write {path}: {error}", "Impossible d'écrire {path} : {error}", "No se pudo escribir {path}: {error}")
}

fn diff_cut(lines: usize, added: usize, removed: usize) -> String {
    tr!(
        "{lines} more lines not shown (+{added} −{removed})",
        "{lines} lignes de plus non affichées (+{added} −{removed})",
        "{lines} líneas más sin mostrar (+{added} −{removed})",
    )
}

fn endings_unified(ending: LineEnding) -> String {
    let ending = match ending {
        LineEnding::Lf => "LF",
        LineEnding::Crlf => "CRLF",
    };
    tr!(
        "The file mixes line endings: they all become {ending}",
        "Le fichier mélange les fins de ligne : elles deviennent toutes {ending}",
        "El archivo mezcla finales de línea: todos pasan a ser {ending}",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh folder in the system temp dir; removed on drop.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("djinio-files-{}", djinio_core::new_id()));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn file(&self, path: &str, content: impl AsRef<[u8]>) -> &Self {
            let full = self.0.join(path);
            fs::create_dir_all(full.parent().unwrap()).unwrap();
            fs::write(full, content).unwrap();
            self
        }

        fn root(&self) -> Root {
            Root::open(&self.0, false).unwrap()
        }

        fn full_access(&self) -> Root {
            Root::open(&self.0, true).unwrap()
        }

        fn text(&self, path: &str) -> String {
            fs::read_to_string(self.0.join(path)).unwrap()
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn list_of(root: &Root, path: Option<&str>, pattern: Option<&str>) -> (String, FileFacts) {
        list(root, &ListArgs { path: path.map(Into::into), pattern: pattern.map(Into::into) }, 100_000).unwrap()
    }

    fn read_of(root: &Root, path: &str, offset: Option<u64>, limit: Option<u64>, budget: usize) -> Result<(String, FileFacts), String> {
        read(root, &ReadArgs { path: path.into(), offset, limit }, budget)
    }

    fn search_of(root: &Root, pattern: &str, path: Option<&str>, glob: Option<&str>) -> Result<(String, FileFacts), String> {
        search(root, &SearchArgs { pattern: pattern.into(), path: path.map(Into::into), glob: glob.map(Into::into) }, 100_000)
    }

    fn edit(dir: &TempDir, path: &str, old: &str, new: &str) -> Result<(Change, String), String> {
        propose_edit(&dir.0, &EditArgs { path: path.into(), old_text: old.into(), new_text: new.into() }, false)
    }

    fn write(dir: &TempDir, path: &str, content: &str) -> Result<(Change, String), String> {
        propose_write(&dir.0, &WriteArgs { path: path.into(), content: content.into() }, false)
    }

    #[test]
    fn a_pdf_with_holes_is_sent_back() {
        let call = |path: &str, content: &str| ToolCall {
            id: "1".into(),
            name: WRITE_FILE.into(),
            arguments: serde_json::json!({ "path": path, "content": content }).to_string(),
        };
        for hole in [
            "{{content_of_crepes.md}}",
            "{{< read_file \"recipes/crepes.md\" >}}",
            "[Contenu de crepes.md]",
            "<content of crepes.md>",
        ] {
            let text = format!("# Menu\n\n## Crepes\n\n  {hole}\n");
            assert!(hollow_pdf(&call("menu.pdf", &text)).unwrap().contains(hole), "{hole}");
            assert_eq!(hollow_pdf(&call("menu.md", &text)), None, "a template has its place elsewhere");
        }
        for fine in ["[crepes.md](crepes.md)", "- [ ] Read crepes.md", "[1]", "```\n{{ title }}\n```", "Dear {{name}},"] {
            assert_eq!(hollow_pdf(&call("menu.pdf", fine)), None, "{fine}");
        }
    }

    // --- What Auto mode asks about ---------------------------------------------------

    #[test]
    fn ordinary_changes_are_not_risky() {
        let dir = TempDir::new();
        let long: String = (0..60).map(|n| format!("line {n}\n")).collect();
        dir.file("src/app.py", "a = 1\nb = 2\n").file("src/long.py", &long);
        assert_eq!(edit(&dir, "src/app.py", "b = 2", "b = 3").unwrap().0.risk, None);
        assert_eq!(write(&dir, "docs/notes.md", "# Notes\n").unwrap().0.risk, None, "a new file");
        // As many lines as before: rewriting a function is an ordinary edit.
        let rewritten = long.replace("line", "row");
        assert_eq!(edit(&dir, "src/long.py", &long, &rewritten).unwrap().0.risk, None);
        let twenty: String = (0..20).map(|n| format!("line {n}\n")).collect();
        assert_eq!(edit(&dir, "src/long.py", &twenty, "").unwrap().0.risk, None);
    }

    #[test]
    fn removing_many_lines_is_risky() {
        let dir = TempDir::new();
        let long: String = (0..60).map(|n| format!("line {n}\n")).collect();
        dir.file("src/long.py", &long);
        let replaced = write(&dir, "src/long.py", "nothing left\n").unwrap().0.risk;
        assert_eq!(replaced, Some(Risk::Removes(59)));
        // Written again, as models do with a file of theirs: nothing much is lost.
        assert_eq!(write(&dir, "src/long.py", &long.replace("line", "row")).unwrap().0.risk, None);
        assert_eq!(edit(&dir, "src/long.py", &long, "").unwrap().0.risk, Some(Risk::Removes(60)));
        assert!(Risk::Removes(60).reason().contains("60"));
    }

    #[test]
    fn files_that_run_by_themselves_are_risky() {
        for path in [
            ".github/workflows/release.yml",
            ".vscode/tasks.json",
            ".husky/pre-commit",
            "web/.npmrc",
            ".envrc",
            ".gitlab-ci.yml",
            "deploy.sh",
            "scripts/Install.PS1",
            "Jenkinsfile",
        ] {
            assert!(runs_by_itself(path), "{path}");
        }
        for path in [
            "src/main.rs",
            "README.md",
            "package.json",
            "web/package-lock.json",
            "vite.config.ts",
            "Dockerfile.dev",
            "requirements-dev.txt",
            ".gitignore",
            "web/.eslintrc.cjs",
            ".prettierrc",
            ".env",
            ".env.example",
            "",
        ] {
            assert!(!runs_by_itself(path), "{path}");
        }
        // Even a new one, or a single word in an old one.
        let dir = TempDir::new();
        dir.file("deploy.sh", "echo demo\n");
        assert_eq!(write(&dir, "run.bat", "echo hi\n").unwrap().0.risk, Some(Risk::Runs));
        assert_eq!(edit(&dir, "deploy.sh", "demo", "app").unwrap().0.risk, Some(Risk::Runs));
    }

    #[cfg(unix)]
    #[test]
    fn a_link_does_not_hide_a_file_that_runs() {
        let dir = TempDir::new();
        dir.file("deploy.sh", "echo hi\n");
        std::os::unix::fs::symlink(dir.0.join("deploy.sh"), dir.0.join("notes.txt")).unwrap();
        assert_eq!(edit(&dir, "notes.txt", "hi", "bye").unwrap().0.risk, Some(Risk::Runs));
    }

    // --- The path guard --------------------------------------------------------------

    #[test]
    fn paths_inside_the_project_resolve_whatever_the_separator() {
        let dir = TempDir::new();
        dir.file("src/main.rs", "fn main() {}\n");
        let root = dir.root();
        for path in ["src/main.rs", "src\\main.rs", "./src/../src/main.rs", " src/main.rs "] {
            let resolved = root.resolve(path, Access::Read).unwrap();
            assert_eq!(resolved.shown, "src/main.rs", "{path}");
            assert!(resolved.exists && resolved.full.ends_with("main.rs"), "{path}");
        }
        // Absolute paths inside the project, as the app knows the folder or canonical.
        let given = dir.0.join("src").join("main.rs");
        assert_eq!(root.resolve(&given.display().to_string(), Access::Read).unwrap().shown, "src/main.rs");
        let canonical = fs::canonicalize(&given).unwrap();
        assert_eq!(root.resolve(&canonical.display().to_string(), Access::Read).unwrap().shown, "src/main.rs");
        assert_eq!(root.resolve("", Access::Folder).unwrap().shown, "");
        assert_eq!(root.resolve(".", Access::Folder).unwrap().shown, "");
        let new = root.resolve("src/new/deep.rs", Access::Write).unwrap();
        assert!(!new.exists && new.full.starts_with(&root.dir));
    }

    #[test]
    fn the_projects_own_name_may_come_first() {
        let dir = TempDir::new();
        dir.file("recipes/omelette.md", "eggs").file("recipes/.env", "TOKEN=1");
        let project = dir.0.join("recipes");
        let root = Root::open(&project, false).unwrap();
        assert_eq!(root.resolve("recipes/omelette.md", Access::Read).unwrap().shown, "omelette.md");
        assert_eq!(root.resolve("recipes", Access::Folder).unwrap().shown, "");
        // The rules apply to what is left, and climbing out stays refused.
        assert!(root.resolve("recipes/.env", Access::Read).unwrap_err().contains("protected"));
        assert!(root.resolve("recipes/../../x", Access::Read).is_err());
        // Something new keeps the path as written: a package often bears its project's name.
        assert_eq!(root.resolve("recipes/new.md", Access::Write).unwrap().shown, "recipes/new.md");
        // Two folders in a row are the project's place on the disk, even for something new.
        let above = dir.0.file_name().unwrap().to_str().unwrap();
        for (path, shown) in [("recipes/menu.pdf", "menu.pdf"), ("recipes/omelette.md", "omelette.md"), ("recipes", "")] {
            assert_eq!(root.resolve(&format!("{above}/{path}"), Access::Folder).unwrap().shown, shown);
        }
        assert!(root.resolve(&format!("{above}/recipes/.env"), Access::Read).unwrap_err().contains("protected"));
        assert!(root.resolve(&format!("{above}/recipes/../../../x"), Access::Read).is_err());
        assert_eq!(root.resolve(&format!("{above}/menu.pdf"), Access::Write).unwrap().shown, format!("{above}/menu.pdf"));
        // And so does everything once such a folder exists.
        dir.file("recipes/recipes/crepes.md", "flour");
        assert_eq!(root.resolve("recipes/crepes.md", Access::Read).unwrap().shown, "recipes/crepes.md");
        assert!(!root.resolve("recipes/omelette.md", Access::Read).unwrap().exists);
    }

    #[test]
    fn paths_out_of_the_project_are_refused() {
        let dir = TempDir::new();
        dir.file("a.txt", "a");
        let elsewhere = TempDir::new();
        elsewhere.file("secret.txt", "s");
        let root = dir.root();
        let outside_file = elsewhere.0.join("secret.txt").display().to_string();
        for path in [
            "..",
            "../x",
            "src/../../x",
            "a.txt/../../x",
            outside_file.as_str(),
            "/etc/passwd",
            "C:/Windows/win.ini",
            "c:\\Windows\\win.ini",
            "C:x",
            "\\\\server\\share\\file.txt",
            "//server/share/file.txt",
            "\\\\?\\C:\\Windows\\win.ini",
            "\\\\.\\PhysicalDrive0",
        ] {
            for access in [Access::Folder, Access::Read, Access::Write] {
                assert!(root.resolve(path, access).is_err(), "{path} ({access:?}) must be refused");
            }
        }
        // `..` that climbs out, even through the project's own absolute path.
        let sneaky = format!("{}/../{}", dir.0.display(), elsewhere.0.file_name().unwrap().to_string_lossy());
        assert!(root.resolve(&sneaky, Access::Read).is_err());
    }

    #[test]
    fn names_windows_reads_differently_are_refused() {
        let dir = TempDir::new();
        dir.file(".env", "TOKEN=1");
        let root = dir.root();
        for path in [".env.", ".env ", "a.txt:stream", ".env::$DATA", "CON", "nul.txt", "src/com1.rs", "lpt9", "a\u{1}b"] {
            assert!(root.resolve(path, Access::Read).is_err(), "{path}");
            assert!(root.resolve(path, Access::Write).is_err(), "{path}");
        }
        assert!(root.resolve("console.rs", Access::Write).is_ok());
        assert!(root.resolve("com10.txt", Access::Write).is_ok());
    }

    #[test]
    fn secret_files_are_refused_for_reading_and_writing() {
        let dir = TempDir::new();
        dir.file(".env", "TOKEN=1").file("config/.env.local", "TOKEN=2");
        let (root, open) = (dir.root(), dir.full_access());
        for path in [
            ".env",
            ".ENV",
            "config/.env.local",
            ".env.production",
            "certs/server.pem",
            "tls.key",
            "a.p12",
            "a.PFX",
            "release.jks",
            "app.keystore",
            "id_rsa",
            "keys/id_ed25519.pub",
            "id_ecdsa",
            "id_dsa",
            ".npmrc",
            ".pypirc",
            ".netrc",
            ".git-credentials",
            "credentials.json",
            "infra/terraform.tfstate",
            "terraform.tfstate.backup",
            ".ssh/config",
            "home/.aws/credentials",
            "prod.env",
            "docker/DB.env",
            ".envrc",
            ".env~",
            ".env-prod",
            ".env_backup",
            ".env.example.local",
            ".envs/.production/.postgres",
            "infra/prod.tfvars",
            "prod.auto.tfvars.json",
            ".htpasswd",
            ".pgpass",
            "deploy.ppk",
            "home/.kube/config",
            ".docker/config.json",
            "config/secrets.yml",
            "secrets.json",
            ".streamlit/secrets.toml",
            "k8s/secret.prod.yaml",
            "credentials.toml",
            "gcp-credentials.json",
            "service-account.json",
            "service_account_prod.json",
            "client_secret_123.json",
        ] {
            // One that exists. A new one may be made, but never in a folder that keeps keys.
            let kept = [".ssh/", ".aws/", ".envs/", ".kube/", ".docker/"].iter().any(|folder| path.contains(folder));
            let missing = !dir.0.join(path).exists();
            assert_eq!(root.resolve(path, Access::Write).is_ok(), missing && !kept, "{path}, new");
            dir.file(path, "x");
            for access in [Access::Read, Access::Write] {
                let error = root.resolve(path, access).unwrap_err();
                assert!(error.contains("protected"), "{path}: {error}");
                assert!(open.resolve(path, access).is_ok(), "{path}: open with Full access");
            }
        }
        for path in [
            ".env.example",
            ".env.sample",
            "config/.env.local.template",
            ".envrc.example",
            ".env-example",
            ".env.dist",
            "example.env",
            "prod.example.env",
            "keys.rs",
            "src/key_utils.rs",
            "monkey.txt",
            "env.ts",
            ".environment",
            ".envoy.yaml",
            "vite-env.d.ts",
            "id_rsa_parser.rs",
            "src/secrets.rs",
            "secrets.md",
            "secrets.example.yml",
            "secrets.yml.example",
            "service-account.example.json",
            "service-account.ts",
            ".kube/deployment.yaml",
            ".docker/nginx.conf",
            "config.json",
            "variables.tf",
        ] {
            // Read: the rules for a file that doesn't exist yet are looser.
            assert!(root.resolve(path, Access::Read).is_ok(), "{path}");
        }
        // Listing a folder that holds secrets is fine: their names show, never their content.
        assert!(root.resolve(".ssh", Access::Folder).is_ok());
    }

    #[test]
    fn git_internals_are_off_limits() {
        let dir = TempDir::new();
        dir.file(".git/config", "[remote] url = https://token@example.org/repo");
        let root = dir.root();
        for path in [".git/config", ".git/hooks/pre-commit", ".GIT/HEAD", "sub/.git/x"] {
            assert!(root.resolve(path, Access::Write).unwrap_err().contains(".git"), "{path}");
            assert!(root.resolve(path, Access::Read).is_err(), "{path}");
        }
        assert!(root.resolve(".git", Access::Folder).is_err());
        assert!(root.resolve(".gitignore", Access::Write).is_ok());
        assert!(root.resolve(".github/workflows/ci.yml", Access::Write).is_ok());
    }

    /// A folder link from the project to elsewhere, if this system lets the tests make one.
    fn folder_link(link: &Path, target: &Path) -> bool {
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(target, link).is_ok()
        }
        #[cfg(windows)]
        {
            if std::os::windows::fs::symlink_dir(target, link).is_ok() {
                return true;
            }
            // Symlinks need a privilege on Windows; junctions don't.
            std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(link)
                .arg(target)
                .output()
                .is_ok_and(|out| out.status.success())
        }
    }

    fn file_link(link: &Path, target: &Path) -> bool {
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(target, link).is_ok()
        }
        #[cfg(windows)]
        {
            std::os::windows::fs::symlink_file(target, link).is_ok()
        }
    }

    #[test]
    fn links_out_of_the_project_are_refused() {
        let dir = TempDir::new();
        let elsewhere = TempDir::new();
        elsewhere.file("secret.txt", "s");
        if !folder_link(&dir.0.join("out"), &elsewhere.0) {
            eprintln!("skipped: this system doesn't let the tests make a folder link");
            return;
        }
        let root = dir.root();
        for access in [Access::Folder, Access::Read, Access::Write] {
            assert!(root.resolve("out/secret.txt", access).is_err(), "{access:?}");
            assert!(root.resolve("out/new.txt", access).is_err(), "{access:?}");
            assert!(root.resolve("out", access).is_err(), "{access:?}");
        }
        // Not followed while listing or searching either.
        let (listed, _) = list_of(&root, None, None);
        assert!(!listed.contains("secret.txt"), "{listed}");
        assert!(search_of(&root, "s", None, None).unwrap().0.starts_with("No matches"));
    }

    #[test]
    fn links_inside_the_project_follow_the_rules_of_their_target() {
        let dir = TempDir::new();
        dir.file(".env", "TOKEN=1").file("docs/readme.md", "hello");
        let elsewhere = TempDir::new();
        if !file_link(&dir.0.join("notes.txt"), &dir.0.join(".env")) {
            eprintln!("skipped: this system doesn't let the tests make a file link");
            return;
        }
        let root = dir.root();
        assert!(root.resolve("notes.txt", Access::Read).unwrap_err().contains("protected"));
        // A broken link can't be checked, so it's refused: writing through it would land anywhere.
        assert!(file_link(&dir.0.join("dangling.txt"), &elsewhere.0.join("nothing.txt")));
        assert!(root.resolve("dangling.txt", Access::Write).is_err());
    }

    #[test]
    fn folder_links_follow_the_rules_of_their_target() {
        let dir = TempDir::new();
        dir.file(".ssh/config", "Host *");
        // Made, then removed at once: the link will point to nothing.
        let gone = TempDir::new().0.clone();
        if !folder_link(&dir.0.join("keys"), &dir.0.join(".ssh")) || !folder_link(&dir.0.join("broken"), &gone) {
            eprintln!("skipped: this system doesn't let the tests make a folder link");
            return;
        }
        let root = dir.root();
        // `keys/config` is `.ssh/config` once the link is resolved.
        assert!(root.resolve("keys/config", Access::Read).unwrap_err().contains("protected"));
        assert!(root.resolve("keys/new", Access::Write).unwrap_err().contains("protected"));
        // A link to a folder that is gone leads nowhere that can be checked.
        assert!(root.resolve("broken/file.txt", Access::Write).is_err());
    }

    // --- Listing -------------------------------------------------------------------

    #[test]
    fn listing_respects_gitignore_and_skips_git() {
        let dir = TempDir::new();
        dir.file(".gitignore", "target/\n*.log\n")
            .file("src/main.rs", "fn main() {}\n")
            .file("src/tools/web.rs", "")
            .file("target/debug/app", "bin")
            .file("app.log", "log")
            .file(".git/HEAD", "ref: refs/heads/main")
            .file(".env", "TOKEN=1");
        let root = dir.root();
        let (text, facts) = list_of(&root, None, None);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(
            lines,
            [
                ".env  (7 B)  (protected: may hold secrets, can't be read)",
                ".gitignore  (14 B)",
                "src/",
                "src/main.rs  (13 B)",
                "src/tools/",
                "src/tools/web.rs  (0 B)",
            ],
            "{text}"
        );
        assert_eq!((facts.count, facts.more), (6, false));
        assert!(list_of(&dir.full_access(), None, None).0.starts_with(".env  (7 B)\n"));

        let (rust, facts) = list_of(&root, None, Some("*.rs"));
        assert_eq!(rust, "src/main.rs  (13 B)\nsrc/tools/web.rs  (0 B)");
        assert_eq!(facts.count, 2);
        let (deep, _) = list_of(&root, None, Some("src/tools/**/*.rs"));
        assert_eq!(deep, "src/tools/web.rs  (0 B)");
        let (below, _) = list_of(&root, Some("src"), Some("tools/*.rs"));
        assert_eq!(below, "src/tools/web.rs  (0 B)");
        let (sub, _) = list_of(&root, Some("src/"), None);
        assert_eq!(sub.lines().next(), Some("src/main.rs  (13 B)"));
        assert!(list_of(&root, None, Some("*.py")).0.starts_with("No file matches"));
        assert!(list(&root, &ListArgs { path: Some("src/main.rs".into()), pattern: None }, 1_000).is_err());
        assert!(list(&root, &ListArgs { path: Some("nope".into()), pattern: None }, 1_000).is_err());
        assert!(list(&root, &ListArgs { path: None, pattern: Some("[".into()) }, 1_000).is_err());
    }

    #[test]
    fn long_listings_show_the_top_levels_first_then_say_how_many_more() {
        let dir = TempDir::new();
        dir.file("deep/a/b/c/far.txt", "");
        for i in 0..MAX_ENTRIES + 10 {
            dir.file(&format!("f{i:03}.txt"), "");
        }
        let (text, facts) = list_of(&dir.root(), None, None);
        assert!(text.contains("deep/\n"), "the top level comes first");
        assert!(!text.contains("far.txt"));
        // 310 files and 5 entries under deep/ (4 folders, 1 file).
        assert!(text.ends_with("…and 15 more. List a subfolder, or give a pattern, to see them."), "{text}");
        assert_eq!(text.lines().count(), MAX_ENTRIES + 1);
        assert_eq!((facts.count, facts.more), (MAX_ENTRIES as u64 + 15, true));
    }

    #[test]
    fn listings_stay_within_the_budget_and_say_how_many_are_left_out() {
        let dir = TempDir::new();
        dir.file("src/deep/far.txt", "");
        for i in 0..50 {
            dir.file(&format!("f{i:02}.txt"), "");
        }
        let root = dir.root();
        let args = |pattern: Option<&str>| ListArgs { path: None, pattern: pattern.map(Into::into) };
        // "f00.txt  (0 B)" and its newline take 15 characters: 6 of them fit in 100.
        let (text, facts) = list(&root, &args(None), 100).unwrap();
        assert!(text.starts_with("f00.txt  (0 B)\n"), "{text}");
        // 53 entries: 50 files, src/, src/deep/ and src/deep/far.txt.
        assert!(text.ends_with("…and 47 more. List a subfolder, or give a pattern, to see them."), "{text}");
        assert_eq!((text.lines().count(), facts.count, facts.more), (7, 53, true));

        let (matching, facts) = list(&root, &args(Some("*.txt")), 100).unwrap();
        assert!(matching.ends_with("…and 45 more. List a subfolder, or give a pattern, to see them."), "{matching}");
        assert_eq!((facts.count, facts.more), (51, true));
        // One entry at least, however small the budget: an empty list would say nothing.
        assert!(list(&root, &args(None), 1).unwrap().0.starts_with("f00.txt  (0 B)\n…and 52 more."));
    }

    // --- Reading -------------------------------------------------------------------

    #[test]
    fn reads_numbered_lines_by_range() {
        let dir = TempDir::new();
        let content: String = (1..=10).map(|i| format!("line {i}\r\n")).collect();
        dir.file("a.txt", &content);
        let root = dir.root();

        let (all, facts) = read_of(&root, "a.txt", None, None, 10_000).unwrap();
        assert!(all.starts_with("     1→line 1\n     2→line 2\n"), "{all:?}");
        assert!(!all.contains('\r') && !all.contains('['), "{all:?}");
        assert_eq!((facts.count, facts.lines, facts.more), (10, Some([1, 10]), false));

        let (part, facts) = read_of(&root, "a.txt", Some(3), Some(2), 10_000).unwrap();
        assert_eq!(part, "     3→line 3\n     4→line 4\n\n[Lines 3–4 of 10. To read on, call read_file with offset 5.]");
        assert_eq!((facts.lines, facts.more), (Some([3, 4]), true));

        let (end, _) = read_of(&root, "a.txt", Some(9), None, 10_000).unwrap();
        assert!(end.ends_with("[Lines 9–10 of 10: the end of the file.]"), "{end}");
        assert!(read_of(&root, "a.txt", Some(11), None, 10_000).unwrap_err().contains("10 lines"));
    }

    #[test]
    fn reading_stays_within_the_budget_and_says_how_to_go_on() {
        let dir = TempDir::new();
        dir.file("long.txt", (1..=100).map(|i| format!("{i:04}\n")).collect::<String>())
            .file("wide.txt", "x".repeat(MAX_LINE_CHARS + 50));
        let root = dir.root();
        let (text, facts) = read_of(&root, "long.txt", None, None, 60).unwrap();
        assert_eq!(facts.lines, Some([1, 4]), "{text}");
        assert!(text.ends_with("call read_file with offset 5.]"), "{text}");
        let (wide, _) = read_of(&root, "wide.txt", None, None, 10).unwrap();
        assert!(wide.ends_with("… [line cut]"), "one line at least, cut");
    }

    #[test]
    fn binaries_and_large_files_are_refused() {
        let dir = TempDir::new();
        dir.file("logo.png", b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR")
            .file("latin1.txt", b"caf\xe9")
            .file("empty.txt", "")
            .file("big.txt", vec![b'a'; MAX_READ_BYTES as usize + 1]);
        let root = dir.root();
        assert!(read_of(&root, "logo.png", None, None, 1_000).unwrap_err().contains("UTF-8"));
        assert!(read_of(&root, "latin1.txt", None, None, 1_000).unwrap_err().contains("UTF-8"));
        assert!(read_of(&root, "big.txt", None, None, 1_000).unwrap_err().contains("too large"));
        assert!(read_of(&root, "missing.txt", None, None, 1_000).unwrap_err().contains("doesn't exist"));
        assert!(read_of(&root, ".", None, None, 1_000).unwrap_err().contains("folder"));
        assert_eq!(read_of(&root, "empty.txt", None, None, 1_000).unwrap().0, "(The file is empty.)");
    }

    #[test]
    fn line_numbers_are_read_however_the_model_writes_them() {
        let args: ReadArgs = parse(r#"{"file_path":"a.rs","offset":"3","limit":2.0}"#).unwrap();
        assert_eq!((args.path.as_str(), args.offset, args.limit), ("a.rs", Some(3), Some(2)));
        let args: ReadArgs = parse(r#"{"path":"a.rs","offset":null,"limit":-4}"#).unwrap();
        assert_eq!((args.offset, args.limit), (None, None));
    }

    // --- Searching -----------------------------------------------------------------

    #[test]
    fn search_lists_matching_lines_and_skips_secrets_and_ignored_files() {
        let dir = TempDir::new();
        dir.file(".gitignore", "build/\n")
            .file("src/main.rs", "use std::io;\nfn main() {\n    println!(\"hi\");\n}\n")
            .file("src/lib.rs", "pub fn main_loop() {}\n")
            .file("build/out.rs", "fn main() {}\n")
            .file(".env", "fn main = secret\n")
            .file("img.bin", b"fn main\0");
        let root = dir.root();
        let (text, facts) = search_of(&root, r"fn main", None, None).unwrap();
        assert_eq!(text, "Matches for /fn main/ in the project:\n\nsrc/lib.rs:1: pub fn main_loop() {}\nsrc/main.rs:2: fn main() {");
        assert_eq!((facts.count, facts.paths.as_slice(), facts.more), (2, ["src/lib.rs".to_owned(), "src/main.rs".to_owned()].as_slice(), false));

        assert!(search_of(&dir.full_access(), "fn main", None, None).unwrap().0.contains(".env:1: fn main = secret"));
        let (only_main, _) = search_of(&root, r"fn main\(", Some("src"), Some("main.*")).unwrap();
        assert!(only_main.ends_with("src/main.rs:2: fn main() {"), "{only_main}");
        assert!(search_of(&root, "(?i)PRINTLN", None, Some("*.rs")).unwrap().0.contains("src/main.rs:3:"));
        assert!(search_of(&root, "nothing here", None, None).unwrap().0.starts_with("No matches"));
        assert!(search_of(&root, "fn (", None, None).unwrap_err().contains("regular expression"));
        assert!(search_of(&root, "TOKEN", Some(".env"), None).unwrap_err().contains("protected"));
        assert!(search_of(&root, "fn", Some(".git"), None).is_err());
    }

    #[test]
    fn search_stops_at_the_cap() {
        let dir = TempDir::new();
        dir.file("many.txt", "hit\n".repeat(MAX_MATCHES + 50));
        let (text, facts) = search_of(&dir.root(), "hit", None, None).unwrap();
        assert_eq!((facts.count, facts.more), (MAX_MATCHES as u64, true));
        assert!(text.ends_with("narrow the search with path or glob.]"), "{text}");
        assert_eq!(text.matches("many.txt:").count(), MAX_MATCHES);
    }

    // --- Changing ------------------------------------------------------------------

    #[test]
    fn edits_need_old_text_to_appear_exactly_once() {
        let dir = TempDir::new();
        dir.file("a.rs", "let x = 1;\nlet y = 1;\nlet zz = 1; aaa\n");
        assert!(edit(&dir, "a.rs", "let w", "let v").unwrap_err().contains("not found"));
        assert!(edit(&dir, "a.rs", " = 1;", " = 2;").unwrap_err().contains("several times"));
        // Overlapping matches count as two.
        assert!(edit(&dir, "a.rs", "aa", "b").unwrap_err().contains("several times"));
        assert!(edit(&dir, "a.rs", "", "x").unwrap_err().contains("empty"));
        assert!(edit(&dir, "a.rs", "let x", "let x").unwrap_err().contains("would not change"));
        assert!(edit(&dir, "nope.rs", "a", "b").unwrap_err().contains("write_file"));

        let (change, diff) = edit(&dir, "a.rs", "let y = 1;", "let y = 2;\nlet y2 = 3;").unwrap();
        assert!(diff.starts_with("--- a/a.rs\n+++ b/a.rs\n@@ -1,3 +1,4 @@\n"), "{diff}");
        assert!(diff.contains("\n-let y = 1;\n+let y = 2;\n+let y2 = 3;\n"), "{diff}");
        assert_eq!(dir.text("a.rs"), "let x = 1;\nlet y = 1;\nlet zz = 1; aaa\n", "nothing written before the user accepts");
        assert_eq!(apply_now(&change).unwrap(), "Edited a.rs: replaced 1 line(s) with 2.");
        assert_eq!(dir.text("a.rs"), "let x = 1;\nlet y = 2;\nlet y2 = 3;\nlet zz = 1; aaa\n");
        let leftovers: Vec<_> = fs::read_dir(&dir.0).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(leftovers.len(), 1, "no temporary file left: {leftovers:?}");
    }

    #[test]
    fn line_endings_and_byte_order_marks_are_kept() {
        let dir = TempDir::new();
        dir.file("win.txt", "\u{feff}one\r\ntwo\r\nthree\r\n");
        let (change, diff) = edit(&dir, "win.txt", "two\nthree", "2\n3").unwrap();
        assert!(!diff.contains('\r') && !diff.contains('\u{feff}'), "{diff:?}");
        apply_now(&change).unwrap();
        assert_eq!(dir.text("win.txt"), "\u{feff}one\r\n2\r\n3\r\n");

        let (change, _) = write(&dir, "win.txt", "uno\ndos\n").unwrap();
        apply_now(&change).unwrap();
        assert_eq!(dir.text("win.txt"), "\u{feff}uno\r\ndos\r\n");

        dir.file("unix.txt", "a\nb\n");
        let (change, _) = write(&dir, "unix.txt", "c\r\nd\r\n").unwrap();
        apply_now(&change).unwrap();
        assert_eq!(dir.text("unix.txt"), "c\nd\n");
    }

    #[test]
    fn new_files_are_all_additions_and_get_their_folders() {
        let dir = TempDir::new();
        let (change, diff) = write(&dir, "src/new/mod.rs", "pub mod a;\npub mod b;\n").unwrap();
        assert_eq!(diff, "--- /dev/null\n+++ b/src/new/mod.rs\n@@ -0,0 +1,2 @@\n+pub mod a;\n+pub mod b;\n");
        assert!(!dir.0.join("src").exists(), "nothing created before the user accepts");
        assert_eq!(apply_now(&change).unwrap(), "Created src/new/mod.rs (2 lines).");
        assert_eq!(dir.text("src/new/mod.rs"), "pub mod a;\npub mod b;\n");
        assert!(write(&dir, "src/new/mod.rs", "pub mod a;\npub mod b;\n").unwrap_err().contains("would not change"));
        assert!(write(&dir, "src", "x").unwrap_err().contains("folder"));
        let (secrets, _) = write(&dir, ".env", "TOKEN=1").unwrap();
        assert!(apply_now(&secrets).is_ok());
        assert!(write(&dir, ".env", "TOKEN=2").unwrap_err().contains("protected"), "never written over");
        assert!(write(&dir, "big.txt", &"a".repeat(MAX_WRITE_BYTES + 1)).unwrap_err().contains("too large"));
    }

    #[test]
    fn a_new_empty_file_still_shows_as_one() {
        let dir = TempDir::new();
        let (change, diff) = write(&dir, "pkg/__init__.py", "").unwrap();
        assert_eq!(diff, "--- /dev/null\n+++ b/pkg/__init__.py\n");
        assert_eq!(apply_now(&change).unwrap(), "Created pkg/__init__.py (0 lines).");
        assert_eq!(dir.text("pkg/__init__.py"), "");
    }

    #[test]
    fn rewriting_a_file_with_mixed_line_endings_says_they_change() {
        let dir = TempDir::new();
        let note = "\\ The file mixes line endings: they all become CRLF\n";
        dir.file("mixed.txt", "one\r\ntwo\r\nthree\n");
        let (change, diff) = write(&dir, "mixed.txt", "one\ntwo\n3\n").unwrap();
        assert!(diff.starts_with(&format!("--- a/mixed.txt\n+++ b/mixed.txt\n{note}@@ ")), "{diff}");
        apply_now(&change).unwrap();
        assert_eq!(dir.text("mixed.txt"), "one\r\ntwo\r\n3\r\n");

        // Only the line endings change: the diff says so instead of being empty.
        dir.file("mixed.txt", "one\r\ntwo\r\nthree\n");
        let (_, diff) = write(&dir, "mixed.txt", "one\ntwo\nthree\n").unwrap();
        assert_eq!(diff, format!("--- a/mixed.txt\n+++ b/mixed.txt\n{note}"));

        // Nothing to say about a file that uses one ending, or about an edit, which leaves
        // the other lines alone.
        dir.file("unix.txt", "a\nb\n");
        assert!(!write(&dir, "unix.txt", "a\r\nc\r\n").unwrap().1.contains("mixes"));
        assert!(!edit(&dir, "mixed.txt", "two", "2").unwrap().1.contains("mixes"));
    }

    #[test]
    fn a_file_changed_since_the_diff_is_not_overwritten() {
        let dir = TempDir::new();
        dir.file("a.txt", "one\n");
        let (change, _) = edit(&dir, "a.txt", "one", "two").unwrap();
        dir.file("a.txt", "one\nadded by the user\n");
        assert!(apply_now(&change).unwrap_err().contains("changed"));
        assert_eq!(dir.text("a.txt"), "one\nadded by the user\n");

        // Created by someone else while the user was deciding.
        let (create, _) = write(&dir, "b.txt", "mine\n").unwrap();
        dir.file("b.txt", "theirs\n");
        assert!(apply_now(&create).unwrap_err().contains("changed"));
        assert_eq!(dir.text("b.txt"), "theirs\n");

        // Deleted meanwhile.
        let (gone, _) = edit(&dir, "b.txt", "theirs", "mine").unwrap();
        fs::remove_file(dir.0.join("b.txt")).unwrap();
        assert!(apply_now(&gone).is_err());
        assert!(!dir.0.join("b.txt").exists());
    }

    #[test]
    fn long_diffs_are_cut_for_the_step() {
        let dir = TempDir::new();
        let content: String = (0..20_000).map(|i| format!("line {i}\n")).collect();
        let (_, diff) = write(&dir, "big.txt", &content).unwrap();
        assert!(diff.len() <= MAX_DIFF_CHARS + 100, "{}", diff.len());
        // Two header lines, a hunk header and the marker; every other line is an addition.
        let shown = diff.lines().count() - 4;
        let left = 20_000 - shown;
        assert!(diff.ends_with(&format!("\n\\ {left} more lines not shown (+{left} −0)\n")), "{:?}", diff.lines().last());
    }

    #[test]
    fn steps_show_the_path_or_the_pattern() {
        let call = |name: &str, arguments: &str| ToolCall { id: "c".into(), name: name.into(), arguments: arguments.into() };
        assert_eq!(input(&call(READ_FILE, r#"{"path":" src/main.rs "}"#)).as_deref(), Some("src/main.rs"));
        assert_eq!(input(&call(EDIT_FILE, r#"{"file_path":"a.rs"}"#)).as_deref(), Some("a.rs"));
        assert_eq!(input(&call(SEARCH_FILES, r#"{"pattern":"fn main"}"#)).as_deref(), Some("fn main"));
        assert_eq!(input(&call(LIST_FILES, r#"{}"#)).as_deref(), Some(""));
        assert_eq!(input(&call(LIST_FILES, r#"{"path":"src/","pattern":"*.rs"}"#)).as_deref(), Some("src/*.rs"));
        assert_eq!(input(&call(LIST_FILES, r#"{"path":"src"}"#)).as_deref(), Some("src"));
        assert_eq!(input(&call(READ_FILE, "{oops")), None);
    }

    #[test]
    fn a_pdf_is_written_from_markdown_and_read_by_page() {
        let dir = TempDir::new();
        let (change, diff) = write(&dir, "docs/lease.pdf", "# Lease\n\nRent: **740**\n").unwrap();
        assert!(diff.starts_with("--- /dev/null") && diff.contains("+Rent: **740**"), "{diff}");
        assert_eq!(change.risk, None);
        apply_now(&change).unwrap();
        assert!(djinio_pdf::is_pdf(&fs::read(dir.0.join("docs/lease.pdf")).unwrap()));

        let (text, facts) = read_of(&dir.root(), "docs/lease.pdf", None, None, 10_000).unwrap();
        assert!(text.starts_with("--- Page 1 ---\nLease") && text.contains("Rent: 740"), "{text}");
        assert_eq!((facts.count, facts.more), (1, false));
        assert!(read_of(&dir.root(), "docs/lease.pdf", Some(2), None, 10_000).is_err());

        // What it takes the place of can't be shown: a look first, and a note on the card.
        let (change, diff) = write(&dir, "docs/lease.pdf", "# Lease\n\nRent: 760\n").unwrap();
        assert_eq!(change.risk, Some(Risk::Replaces));
        assert!(diff.starts_with("--- a/docs/lease.pdf\n") && diff.contains("\n\\ "), "{diff}");
        assert!(edit(&dir, "docs/lease.pdf", "760", "780").unwrap_err().contains("write_file"));
        assert!(write(&dir, "empty.pdf", " \n").is_err());
        dir.file("fake.pdf", "not one");
        assert!(read_of(&dir.root(), "fake.pdf", None, None, 100).is_err());
    }

    #[test]
    fn several_names_may_be_asked_for_at_once() {
        let dir = TempDir::new();
        dir.file("crepes.md", "flour").file("omelette.md", "eggs").file("notes/plan.md", "x").file("a.txt", "x");
        let root = dir.root();
        let listed = |pattern| list_of(&root, None, Some(pattern)).0;
        for pattern in ["./crepes.md|omelette.md", "crepes.md | omelette.md|", "{crepes,omelette}.md"] {
            let text = listed(pattern);
            assert!(text.contains("crepes.md") && text.contains("omelette.md") && !text.contains("plan"), "{text}");
        }
        assert!(listed("notes/*.md|a.txt").contains("notes/plan.md"));
        // Nothing found: the model is told what there is, instead of giving up.
        let none = listed("tart.md");
        assert!(none.starts_with("No file matches \"tart.md\"") && none.contains("omelette.md"), "{none}");
    }

    #[test]
    fn a_wrong_path_says_what_is_there() {
        let dir = TempDir::new();
        dir.file("omelette.md", "3 eggs").file("photos/one.txt", "x").file(".env", "KEY=1");
        let root = dir.root();
        for path in ["recipes", "recipes/omelette.md", "C:/Users/someone", "../other"] {
            let names = root.way_back(&format!("{{\"path\":\"{path}\"}}")).unwrap();
            assert!(names.ends_with("omelette.md, photos/") || names.ends_with("photos/, omelette.md"), "{names}");
        }
        assert_eq!(root.way_back(r#"{"path":"photos"}"#), None);
        assert_eq!(root.way_back(r#"{"pattern":"*.rs"}"#), None);
    }
}
